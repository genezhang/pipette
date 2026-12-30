#!/usr/bin/env python3
"""LoRA (or full) supervised fine-tuning of a small chat model on query-writing conversations.

    python sft.py --data train.jsonl --model ~/models/qwen35-4b --out runs/p1-4b [--epochs 2] [--full]
    python sft.py --data train.jsonl --model ... --check-only     # tokenise and report, no GPU work
    python sft.py --data train.jsonl --model Qwen/Qwen4-35B-A3B-FP8 --tokenizer <snapshot>/tokenizer-compat \\
        --out runs/p1-35b --limit 2000

A mixture-of-experts model (Qwen4-35B-A3B) gets LoRA on attention and on each layer's shared expert,
not on the routed experts; an FP8 checkpoint is loaded through transformers' fine-grained FP8
quantizer and trains in bf16 on top of it. Its native tokenizer uses a new encoding protocol; pass
--tokenizer <snapshot>/tokenizer-compat, whose Jinja template renders exactly as llama-server does.

Each line of --data is {"id": ..., "messages": [{"role": "system"|"user"|"assistant", "content": ...}]},
as export_sft.py writes it. Loss is on every assistant turn (its text and the end-of-turn token) and
on nothing else; a two-turn example (a rejected answer, the diagnostic, the corrected answer) trains
both answers unless the record marks the first with "skip_turns": [index of that assistant message].

Assistant-turn boundaries are found by rendering the conversation up to each assistant turn with the
model's own chat template (thinking disabled) and checking that the rendering is a prefix of the full
conversation; an unstable boundary gets no loss and is counted.

Batches group examples of similar length and pad on the right, so no example sees another's tokens
(packing would leak state through the linear-attention layers). The cross-entropy is computed in
chunks from the last hidden state, so the [tokens, vocabulary] logits are never held at once.

Prints one STEP line per optimizer step (tokens, seconds, tokens/s, peak memory) for the throughput
measurements in docs/design/pipette_small_model.md.
"""
import argparse
import json
import math
import os
import random
import time
from pathlib import Path


def render(tok, messages, add_generation_prompt):
    return tok.apply_chat_template(messages, tokenize=False, add_generation_prompt=add_generation_prompt,
                                   enable_thinking=False)


def build(tok, rec, max_len):
    """input ids and labels for one conversation, or None if it is longer than max_len."""
    msgs = rec["messages"]
    full = render(tok, msgs, False)
    ids = tok(full, add_special_tokens=False)["input_ids"]
    if max_len and len(ids) > max_len:
        return None
    labels = [-100] * len(ids)
    skip = set(rec.get("skip_turns", ()))
    bad = 0
    for k, m in enumerate(msgs):
        if m["role"] != "assistant" or k in skip:
            continue
        prefix = render(tok, msgs[:k], True)
        upto = render(tok, msgs[:k + 1], False)
        if not full.startswith(upto) or not upto.startswith(prefix):
            bad += 1
            continue
        a = len(tok(prefix, add_special_tokens=False)["input_ids"])
        b = len(tok(upto, add_special_tokens=False)["input_ids"])
        if tok(upto, add_special_tokens=False)["input_ids"] != ids[:b]:
            bad += 1
            continue
        # the rendered turn may end with a newline after the end-of-turn token: no loss on it
        while b > a and tok.decode(ids[b - 1:b]).strip() == "":
            b -= 1
        labels[a:b] = ids[a:b]
    return {"ids": ids, "labels": labels, "bad": bad, "trained": sum(1 for x in labels if x != -100)}


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--data", required=True)
    ap.add_argument("--model", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--epochs", type=float, default=2.0)
    ap.add_argument("--lr", type=float, default=2e-4, help="LoRA default; use about 1e-5 with --full")
    ap.add_argument("--full", action="store_true", help="train every weight instead of a LoRA adapter")
    ap.add_argument("--lora-r", type=int, default=32)
    ap.add_argument("--batch-tokens", type=int, default=16384, help="padded tokens per micro-batch")
    ap.add_argument("--grad-accum", type=int, default=4)
    ap.add_argument("--max-len", type=int, default=8192)
    ap.add_argument("--max-steps", type=int, default=0, help="stop after this many optimizer steps (smoke tests)")
    ap.add_argument("--ce-chunk", type=int, default=1024)
    ap.add_argument("--no-checkpointing", action="store_true",
                    help="keep activations instead of recomputing them (faster, more memory)")
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--check-only", action="store_true")
    ap.add_argument("--tokenizer", default="",
                    help="tokenizer and chat template to render with (default: --model). For Qwen4, the "
                         "checkpoint's tokenizer-compat/ directory: its Jinja template is what llama-server serves")
    ap.add_argument("--limit", type=int, default=0,
                    help="train on the first N records after a seeded shuffle (0 = all)")
    ap.add_argument("--gpu-cap-gib", type=float, default=0,
                    help="torch memory cap, so an over-allocation fails cleanly (0 = none)")
    a = ap.parse_args()

    from transformers import AutoTokenizer
    tok = AutoTokenizer.from_pretrained(a.tokenizer or a.model)
    if tok.pad_token is None:
        tok.pad_token = tok.eos_token
    recs = [json.loads(l) for l in open(a.data) if l.strip()]
    if a.limit:
        random.Random(a.seed).shuffle(recs)
        recs = recs[:a.limit]
    items, long_, bad = [], 0, 0
    for r in recs:
        it = build(tok, r, a.max_len)
        if it is None:
            long_ += 1
            continue
        bad += it["bad"]
        if it["trained"]:
            items.append(it)
    L = [len(x["ids"]) for x in items]
    T = [x["trained"] for x in items]
    print(f"records {len(recs)}: kept {len(items)}, longer than {a.max_len}: {long_}, unstable turns: {bad}", flush=True)
    if items:
        print(f"tokens/example min {min(L)} median {sorted(L)[len(L) // 2]} max {max(L)}; "
              f"total {sum(L)}, trained {sum(T)}", flush=True)
    if a.check_only or not items:
        return

    import torch
    import torch.nn.functional as F
    from torch.utils.checkpoint import checkpoint
    from transformers import AutoModelForCausalLM, get_cosine_schedule_with_warmup

    random.seed(a.seed)
    torch.manual_seed(a.seed)
    if a.gpu_cap_gib:
        total = torch.cuda.get_device_properties(0).total_memory
        torch.cuda.set_per_process_memory_fraction(min(0.99, a.gpu_cap_gib * 2**30 / total))
    model = AutoModelForCausalLM.from_pretrained(a.model, dtype=torch.bfloat16, device_map="cuda",
                                                 attn_implementation="sdpa")
    if not a.no_checkpointing:
        model.gradient_checkpointing_enable()
    model.config.use_cache = False
    if a.full:
        params = [p for p in model.parameters() if p.requires_grad]
    else:
        from peft import LoraConfig, get_peft_model
        model.enable_input_require_grads()
        model = get_peft_model(model, LoraConfig(
            r=a.lora_r, lora_alpha=2 * a.lora_r, lora_dropout=0.05, task_type="CAUSAL_LM",
            target_modules=r"model\.layers\.\d+\.(self_attn\.(q_proj|k_proj|v_proj|o_proj)|"
                           r"linear_attn\.(in_proj_qkv|in_proj_z|out_proj)|"
                           r"mlp\.(shared_expert\.)?(gate_proj|up_proj|down_proj))"))
        model.print_trainable_parameters()
        params = [p for p in model.parameters() if p.requires_grad]
    inner = model.base_model.model if not a.full else model
    print("model loaded; cuda GiB", round(torch.cuda.memory_allocated() / 2**30, 1), flush=True)

    def batches():
        """Micro-batches of similar-length examples, at most --batch-tokens padded tokens each, shuffled."""
        order = sorted(range(len(items)), key=lambda i: len(items[i]["ids"]))
        out, cur = [], []
        for i in order:
            n = len(items[i]["ids"])
            if cur and n * (len(cur) + 1) > a.batch_tokens:
                out.append(cur)
                cur = []
            cur.append(i)
        if cur:
            out.append(cur)
        random.shuffle(out)
        return out

    def ce(w, h, t):
        return F.cross_entropy(F.linear(h, w).float(), t, reduction="sum")

    def loss_of(idx):
        n = max(len(items[i]["ids"]) for i in idx)
        ids = torch.full((len(idx), n), tok.pad_token_id, dtype=torch.long)
        lab = torch.full((len(idx), n), -100, dtype=torch.long)
        att = torch.zeros((len(idx), n), dtype=torch.long)
        for r, i in enumerate(idx):
            x = items[i]
            ids[r, :len(x["ids"])] = torch.tensor(x["ids"])
            lab[r, :len(x["labels"])] = torch.tensor(x["labels"])
            att[r, :len(x["ids"])] = 1
        ids, lab, att = ids.cuda(), lab.cuda(), att.cuda()
        h = inner.model(input_ids=ids, attention_mask=att, use_cache=False).last_hidden_state[:, :-1]
        t = lab[:, 1:]
        keep = t != -100
        h, t = h[keep], t[keep]
        w = inner.lm_head.weight
        tot = h.new_zeros((), dtype=torch.float32)
        for s in range(0, h.shape[0], a.ce_chunk):
            tot = tot + checkpoint(ce, w, h[s:s + a.ce_chunk], t[s:s + a.ce_chunk], use_reentrant=False)
        return tot, int(keep.sum()), int(att.sum())

    per_epoch = math.ceil(len(batches()) / a.grad_accum)
    total = a.max_steps or math.ceil(per_epoch * a.epochs)
    opt = torch.optim.AdamW(params, lr=a.lr, weight_decay=0.0)
    sched = get_cosine_schedule_with_warmup(opt, max(1, total // 20), total)
    model.train()
    step, t0 = 0, time.time()
    Path(a.out).mkdir(parents=True, exist_ok=True)
    while step < total:
        bs = batches()
        for g in range(0, len(bs), a.grad_accum):
            group = bs[g:g + a.grad_accum]
            torch.cuda.reset_peak_memory_stats()
            ts = time.time()
            n_tok = sum(len(items[i]["ids"]) for b in group for i in b)
            n_ans = sum(items[i]["trained"] for b in group for i in b)
            run = 0.0
            for b in group:
                l, n, _ = loss_of(b)
                (l / max(n_ans, 1)).backward()
                run += l.item()
            torch.nn.utils.clip_grad_norm_(params, 1.0)
            opt.step()
            sched.step()
            opt.zero_grad(set_to_none=True)
            step += 1
            dt = time.time() - ts
            print(f"STEP {step}/{total} loss={run / max(n_ans, 1):.4f} tokens={n_tok} answer_tokens={n_ans} "
                  f"time={dt:.1f}s tok/s={n_tok / dt:.0f} lr={sched.get_last_lr()[0]:.2e} "
                  f"peak={torch.cuda.max_memory_allocated() / 2**30:.1f}GiB", flush=True)
            if step >= total:
                break
    model.save_pretrained(a.out)
    tok.save_pretrained(a.out)
    print(f"saved {a.out}; {step} steps in {time.time() - t0:.0f}s", flush=True)


if __name__ == "__main__":
    main()

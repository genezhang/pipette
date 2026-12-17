#!/usr/bin/env python3
"""Merge a LoRA adapter from sft.py into its base model and save a plain Hugging Face checkpoint.

    python merge_lora.py --base ~/models/qwen35-4b --adapter runs/p1-4b --out ~/models/p1-4b-merged
    python convert_hf_to_gguf.py ~/models/p1-4b-merged --outtype bf16 --outfile p1-4b.gguf

Merging and converting the whole model goes through the same converter as the base model, so a
GGUF of a trained model is laid out exactly like the base model's (llama.cpp reorders the
linear-attention projections on conversion; a separately converted adapter would need the same
reordering applied to its matrices). Runs on the CPU unless --device is given.

--check compares the merged model's logits with base+adapter on one short input and fails if
they differ by more than bf16 rounding.
"""
import argparse
import shutil
from pathlib import Path


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--base", required=True)
    ap.add_argument("--adapter", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--device", default="cpu")
    ap.add_argument("--check", action="store_true")
    a = ap.parse_args()

    import torch
    from peft import PeftModel
    from transformers import AutoModelForCausalLM, AutoTokenizer

    tok = AutoTokenizer.from_pretrained(a.base)
    base = AutoModelForCausalLM.from_pretrained(a.base, dtype=torch.bfloat16, device_map=a.device)
    model = PeftModel.from_pretrained(base, a.adapter)
    ids = tok("SELECT count(*) FROM orders WHERE status = 'shipped'", return_tensors="pt")["input_ids"].to(a.device)
    if a.check:
        with torch.no_grad():
            ref = model(input_ids=ids).logits.float()
    merged = model.merge_and_unload()
    if a.check:
        with torch.no_grad():
            got = merged(input_ids=ids).logits.float()
        diff = (got - ref).abs().max().item()
        scale = ref.abs().max().item()
        print(f"merge check: max |logit diff| {diff:.4f} (max |logit| {scale:.2f})", flush=True)
        if diff > 0.05 * max(scale, 1.0):
            raise SystemExit("merged model differs from base+adapter beyond bf16 rounding")
    merged.save_pretrained(a.out, safe_serialization=True)
    tok.save_pretrained(a.out)
    # the converter reads the base model's config files for the multimodal parts and the template
    for name in ("config.json", "preprocessor_config.json", "video_preprocessor_config.json", "chat_template.jinja"):
        src = Path(a.base) / name
        if src.exists() and not (Path(a.out) / name).exists():
            shutil.copy(src, Path(a.out) / name)
    print("merged model saved to", a.out, flush=True)


if __name__ == "__main__":
    main()

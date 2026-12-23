"""The generator's own record of what happened, one JSON object per line, and the arithmetic behind it.

Amounts are computed here with Decimal from what the script intended (quantity, price, discount, rate), never
read back from the database. `oracle.py` later computes expected answers from this file alone.
"""
import json
from decimal import ROUND_HALF_UP, Decimal

CENT = Decimal("0.01")


def D(x):
    return x if isinstance(x, Decimal) else Decimal(str(x))


def money(x):
    x = D(x)
    q = abs(x).quantize(CENT, ROUND_HALF_UP)
    return -q if x < 0 else q


def line_net(qty, price, disc=0):
    """Untaxed amount of a document line."""
    return money(D(qty) * D(price) * (1 - D(disc) / 100))


def line_tax(net, pct):
    return money(D(net) * D(pct) / 100)


class Ledger:
    def __init__(self, path, size=None):
        self.path = path
        self.f = open(path, "r+" if size is not None else "w", encoding="utf-8")
        if size is not None:       # resume: drop what was written after the last committed day
            self.f.truncate(size)
            self.f.seek(size)

    def __call__(self, ev, **kw):
        self.f.write(json.dumps({"ev": ev, **kw}, default=self._enc, ensure_ascii=False) + "\n")

    @staticmethod
    def _enc(o):
        if isinstance(o, Decimal):
            return str(o)
        return o.isoformat(sep=" ") if hasattr(o, "hour") else o.isoformat()

    def tell(self):
        self.f.flush()
        return self.f.tell()


def read(path):
    with open(path, encoding="utf-8") as f:
        for line in f:
            yield json.loads(line)

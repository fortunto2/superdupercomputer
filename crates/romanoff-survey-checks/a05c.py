"""One-off Python referee check using exact integer arithmetic and modular powers.

A05 witness. Certify the prime found by the referee via Lucas's criterion."""
from math import isqrt, prod

from sympy import isprime

A = 47867742232066880047611079
M = 66483034025018711639862527490
small = A + M - 2**9
assert small == 66530901767250778519910138057 and isprime(small)
print(f"Second term minus 512 = {small} (SymPy)")

p = 2193987990567849550995511018217
q = 19742890995679302704948447

# Each base has order n-1. Trial division covers all leaves up to 11961063509.
def certify(n, base, factors):
    assert prod(factors) == n - 1
    assert pow(base, n - 1, n) == 1
    for r in set(factors):
        assert pow(base, (n - 1) // r, n) != 1


leaves = (2, 613, 616391, 2184209, 11961063509)
for r in (*leaves, 29, 479):
    assert all(r % d for d in range(2, isqrt(r) + 1))
certify(q, 5, leaves)
certify(p, 3, (2, 2, 2, 29, 479, q))
assert p + 2**5 == A + 33 * M
print(f"Prime p = {p}, p + 32 = A + 33M")

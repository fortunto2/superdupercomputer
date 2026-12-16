"""One-off Python referee check using exact integer arithmetic and SymPy.

A05 part 2: is the printed modulus a typo? Compare printed M with M' = 66483084961588510124010691590
(candidate reported in a public issue) and with the product of the covering primes; test whether A mod M'
covers every n - s*2^a (s = +-1) by a prime of M'. Exact integers."""
from math import gcd, lcm, prod
from sympy import factorint, n_order
A = 47867742232066880047611079
Mp = 66483034025018711639862527490   # printed (PAMS per secondary quote, and Sun-Le 2001 p.183)
Mc = 66483084961588510124010691590   # candidate correction
for name, M in (("printed", Mp), ("candidate", Mc)):
    f = factorint(M)
    odd = [p for p in f if p != 2]
    T = lcm(*(n_order(2, p) for p in odd))
    unc = {s: [a for a in range(T) if all((A - s * pow(2, a, p)) % p for p in odd)] for s in (1, -1)}
    print(f"{name}: M = {' * '.join(map(str, sorted(f)))}  squarefree={all(e == 1 for e in f.values())}")
    print(f"   period T = {T}; uncovered a (n = 2^a + p^k): {len(unc[1])} e.g. {unc[1][:6]}; (n = -2^a + p^k): {len(unc[-1])} e.g. {unc[-1][:6]}")
# digit diff
sp, sc = str(Mp), str(Mc)
print("digit positions differing:", [i for i in range(len(sp)) if sp[i] != sc[i]], sp, sc)
cover = [2, 3, 5, 7, 11, 13, 17, 19, 31, 37, 41, 61, 73, 97, 109, 151, 241, 257, 331]
print("product of {2} u covering primes:", prod(cover), "== candidate:", prod(cover) == Mc)

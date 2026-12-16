"""Rigorous LOWER bound for S = sum_{d squarefree odd, (d, 2^240-1)=1} f(d) gcd(e(d),240)/e(d),
f(p)=1/(p-2), e(d)=ord_d(2). All terms are positive, so any finite subset is a lower bound.
One-off Python referee check using exact fractions for a finite subsum."""
from fractions import Fraction
from math import gcd
from sympy import primerange, n_order
ell = 2**240 - 1
P1, P2 = 3_000_000, 20_000
ords = []
for p in primerange(3, P1):
    if ell % p == 0:
        continue
    ords.append((p, n_order(2, p)))
g = lambda e: Fraction(gcd(e, 240), e)
# A balanced reduction avoids adding each term to a multi-million-bit denominator.
def exact_sum(terms):
    while len(terms) > 1:
        terms = [sum(terms[i:i + 2]) for i in range(0, len(terms), 2)]
    return terms[0]

S1 = exact_sum([Fraction(1, p - 2) * g(e) for p, e in ords])
small = [(p, e) for p, e in ords if p < P2]
rows = []
for i, (p, ep) in enumerate(small):
    row = Fraction(0)
    for q, eq in small[i + 1:]:
        e = ep * eq // gcd(ep, eq)
        row += Fraction(1, (p - 2) * (q - 2)) * Fraction(gcd(e, 240), e)
    rows.append(row)
S2 = exact_sum(rows)
print("primes kept:", len(ords), " pairs from primes <", P2)
print("1 + sum_p           =", float(1 + S1))
print("S >= 1.09352:", 1 + S1 + S2 >= Fraction(109352, 100000))

"""One-off Python referee check using exact integer arithmetic and SymPy.

A05: exact check of Sun's residue class A mod M (Sun 2000, quoted in Sun-Le, Acta Arith. 99 (2001) p.183)
against n = s*2^a + p^alpha and n = s*2^a - p^alpha. Pure integers, no floating point."""
from math import gcd, lcm
from sympy import factorint, isprime, n_order
A = 47867742232066880047611079
M = 66483034025018711639862527490
fM = factorint(M)
print("M =", " * ".join(f"{p}^{e}" if e > 1 else str(p) for p, e in sorted(fM.items())))
ords = {p: n_order(2, p) for p in fM if p != 2}
print("ord_p(2):", ords)
T = lcm(*ords.values())
print("period T = lcm ord =", T, "; A odd:", A % 2 == 1, "; gcd(A,M) =", gcd(A, M))
# n - s*2^a must share a prime with M (else Dirichlet gives primes in that class)
fails = {+1: [], -1: []}
for s in (+1, -1):
    for a in range(T):
        if all((A - s * pow(2, a, p)) % p for p in fM if p != 2) and (A - s * (2**a if a == 0 else 0)) % 2:
            fails[s].append(a)
print("a in [0,T) with gcd(A - 2^a, M) = 1 :", fails[+1])
print("a in [0,T) with gcd(A + 2^a, M) = 1 :", fails[-1])
# explicit witness for a = 5, plus sign: smallest prime p = A - 32 + k*M
p, k = A - 32, 0
while not isprime(p):
    p += M; k += 1
n = p + 32
print(f"witness: k={k}, p={p} is a probable prime (see a05c.py for proof), n = p + 2^5 = {n}, n mod M == A: {n % M == A}")

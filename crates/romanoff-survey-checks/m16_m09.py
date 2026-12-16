"""One-off Python referee check using exact integer arithmetic and SymPy.

Independent check of Elsholtz & Schlage-Puchta, Rom6k, Theorem 2 constants.
Exact integers for factorisation / totients; mpmath (60 digits) for logs and products."""
from fractions import Fraction
from sympy import factorint, cyclotomic_poly, divisors, primerange, Symbol
import mpmath as mp
mp.mp.dps = 60
X = Symbol('x')
ell = 2**240 - 1
# factor 2^240-1 through cyclotomic pieces Phi_d(2), d | 240
primes = {}
for d in divisors(240):
    v = int(cyclotomic_poly(d, X).subs(X, 2))
    for p, e in factorint(v).items():
        primes[p] = primes.get(p, 0) + e
prod = 1
for p, e in primes.items():
    prod *= p**e
assert prod == ell, "factorisation incomplete"
ps = sorted(primes)
print("number of distinct primes of 2^240-1:", len(ps), "largest:", ps[-1])
assert all(primes[p] >= 1 for p in ps)
phi = ell
for p in ps:
    phi = phi // p * (p - 1)
# exact ratio ell/phi
r = Fraction(ell, phi)
C3 = 1
for p in ps:
    C3 *= Fraction(p - 1, p - 2)
print("ell/phi(ell) =", mp.mpf(r.numerator) / r.denominator)
print("C3 = prod_{p|ell} (1+1/(p-2)) =", mp.mpf(C3.numerator) / C3.denominator)
ln2 = mp.log(2)
ceil_ = (mp.mpf(r.numerator) / r.denominator) / (240 * ln2)
print("M09 first-moment ceiling ell/(240 phi ln2) =", mp.nstr(ceil_, 25))

# twin-prime constant C2 = prod_{p>2} (1 - 1/(p-1)^2), via known high-precision value, cross-checked by partial product
C2_known = mp.mpf('0.660161815846869573927812110014555778432623360284733413319448423')
part = mp.mpf(1)
for p in primerange(3, 2_000_000):
    part *= 1 - mp.mpf(1) / (p - 1) ** 2
print("C2 partial (p<2e6):", mp.nstr(part, 15), " known:", mp.nstr(C2_known, 15))
C3f = mp.mpf(C3.numerator) / C3.denominator
for C1 in (mp.mpf(8), mp.mpf('7.8209')):
    K = C1 * C2_known * C3f / (240 * ln2)
    print(f"C1={C1}: coefficient K = C1*C2*C3/(240 ln2) = {mp.nstr(K, 15)}")
print("Wu factor:", mp.nstr(1 + K * mp.mpf('1.0991'), 12))
K = 8 * C2_known * C3f / (240 * ln2)
print("printed path: 1 + 0.1429*1.0991 =", Fraction(1429, 10000) * Fraction(10991, 10000) + 1)
print("exact-K path:  1 + K*1.0991 =", mp.nstr(1 + K * mp.mpf('1.0991'), 15))
print("largest S compatible with c=0.15705 given exact K:", mp.nstr(mp.mpf('0.15705') / K, 12))
for c in (mp.mpf('0.15705'), mp.mpf('0.1429') * mp.mpf('1.0991'), K * mp.mpf('1.0991')):
    unique = (1 - c) * ceil_
    atleast = (1 - c / 2) * ceil_   # Pintz Lemma 3 with 1 < D=1+c < 2: (2+1-D)/(2*1) * M
    print(f"c={mp.nstr(c, 12)}: unique-rep density >= {mp.nstr(unique, 10)}, r>=1 density >= {mp.nstr(atleast, 10)}")

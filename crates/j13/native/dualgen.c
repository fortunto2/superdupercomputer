/* dualgen: H cells (linear 3-graphs, max degree 3, no isolated vertex, tau >= t) through the dual.
 *
 *   geng -q -D3 M N2:N2 | dualgen M N3 T [flags] > cand.txt                  (Q mode: base Q, place N3 triples)
 *   genbg -q -d0:3 -D3:3 -Z1 M N3 | dualgen M N3 T -t N2 [flags] > cand.txt  (T mode: base triples, place N2 Q-edges)
 *   flags (example: -o 4096 -i -b): -o K isomorph rejection with up to K automorphisms of
 *   the base, -i tau check through the new piece only, -b look-ahead tau bound, -l CALLS lazy-group threshold.
 *
 * Dual of H: nodes = the M edges of H; a degree-2 vertex of H = an edge of the simple
 * graph Q (stdin, graph6, max degree 3); a degree-3 vertex = a triple of nodes; a degree-1 vertex = a mark. Every
 * node has exactly 3 incidences, so marks(x) = 3 - degQ(x) - triples(x) are forced. Linearity of H = no two
 * Q-edges/triples share two nodes. tau(H) = the least number of pieces (subsets of a Q-edge or a triple, singletons
 * allowed) partitioning the nodes. Prints one line per (Q, triples) with tau >= T: "a-b ... a.b.c ...".
 * F7-free by has_f7() (rechecked by the caller); with -o each class is printed about once per base (up to
 * the automorphism cap), the caller still dedupes by canon. Exact: every (Q, T) with Q in the input is tried, triples
 * in index order, pruned only by monotone conditions (tau only falls, an F7 stays, capacity only shrinks as pieces
 * are added).
 */
#include <signal.h>
#include <sys/resource.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define MAXM 22
static int M, N3, N2 = -1, L; /* L = T - 1: a partition into <= L pieces refutes */
static uint32_t nb[MAXM], full;   /* nb[x]: nodes sharing a Q-edge or a triple with x */
static int cap[MAXM], used[MAXM]; /* cap = 3 - incidences of the base; used = incidences placed so far */
static uint32_t cand[4096];       /* candidate triples (Q mode) or pairs (T mode) as node masks */
static int ncand;
static uint32_t chosen[64], qedge[64];
static int nchosen, nqedge;
static uint64_t *stamp, gen_id = 1, genc = 1; /* genc: every memo generation, from one counter */
static uint8_t *memo;
static unsigned long long nin, npre, nout, ncalls;
static volatile sig_atomic_t stop; /* SIGTERM: finish with the stats line, marked incomplete */
/* Isomorph rejection (-o K). The placed pieces are chosen in increasing candidate index, so a
   placement is a set S of indices built in increasing order. Of each Aut(base)-orbit only the S whose sorted index
   list is lexicographically least is kept. That test is hereditary: if g P < P for the set P chosen so far, then
   g S < S for every S that extends P by larger indices (the least element of g S ^ S lies in g S). So a prefix is cut
   as soon as one automorphism maps it below itself. Exact with any subset of Aut(base) (only rejections use g, and
   the least member of an orbit is never rejected), so the group is enumerated up to K elements. tau, F7, capacity,
   linearity and the slack are invariant under Aut(base); the least S's prefixes are valid by monotonicity. */
static int grpcap, ngrp, incr, bound;
static unsigned long long ndoom;
/* Lazy group: a base is first searched without automorphisms and its output buffered; only if it
   takes more than lazy cover calls is the search dropped and redone with the group (most bases are cheap, and the
   group costs more than their search: window row n1 = 0, 1e6 Q bases, 3.8 s plain vs 34 s with groups). */
static long long lazy = 2000, basecalls;
static int aborted;
static FILE *out;
static uint8_t (*grp)[MAXM];
static uint16_t *gmap;           /* gmap[g * ncand + i] = index of the image of candidate i under g */
static int pidx[64], npidx;      /* indices of the placed pieces, increasing */
static unsigned long long nrej, ngrpsum, nbig, nlazy;
static void on_term(int sig) { (void)sig; stop = 1; }

static int cover(uint32_t mask, int pieces) {
  if (mask == full) return 1;
  int rem = M - __builtin_popcount(mask), a = 0;
  if (pieces + (rem + 2) / 3 > L) return 0;
  for (int k = 0; k < nchosen; k++) a += !(chosen[k] & mask);
  if (pieces + (rem - a + 1) / 2 > L) return 0; /* a free triples, the other pieces have <= 2 nodes */
  if (stamp[mask] == gen_id && memo[mask] <= pieces) return 0; /* failed before with <= this many pieces */
  int x = __builtin_ctz(~mask);
  uint32_t bx = 1u << x;
  for (int k = 0; k < nchosen; k++) /* triples through x with both others free */
    if ((chosen[k] & bx) && !(chosen[k] & mask) && cover(mask | chosen[k], pieces + 1)) return 1;
  uint32_t f = nb[x] & ~mask; /* a pair: a Q-edge, or two nodes of a triple (its third node is taken) */
  while (f) {
    int y = __builtin_ctz(f);
    f &= f - 1;
    if (cover(mask | bx | (1u << y), pieces + 1)) return 1;
  }
  if (cover(mask | bx, pieces + 1)) return 1;
  stamp[mask] = gen_id;
  memo[mask] = (uint8_t)pieces;
  return 0;
}

static int refuted(void) { /* tau <= L for the current structure */
  gen_id = ++genc;
  ncalls++;
  if (++basecalls > lazy && !ngrp && grpcap) aborted = 1;
  return cover(0, 0);
}

/* The same after adding piece t to a structure that was not refuted: a partition into <= L
   pieces must then use a sub-piece of t with >= 2 nodes (singletons existed before), so only those starts are tried. */
static int refuted_new(uint32_t t) {
  uint32_t a = t & -t, b = (t ^ a) & -(t ^ a), c = t ^ a ^ b;
  uint32_t starts[4] = {t, a | b, a | c, b | c};
  for (int k = 0; k < (c ? 4 : 1); k++) {
    gen_id = ++genc;
    ncalls++;
    if (++basecalls > lazy && !ngrp && grpcap) aborted = 1;
    if (cover(starts[k], 1)) return 1;
  }
  return 0;
}

/* F7 (AG(2,3) minus two points) in H <=> a triple {a,b,c} and two nodes d, e outside it, each sharing a piece with
   each of a, b, c, and d, e sharing none. Monotone: d and e have all 3 incidences used
   by their pieces with a, b, c, so they can never come to share a piece. */
static int has_f7(void) {
  for (int k = 0; k < nchosen; k++) {
    uint32_t t = chosen[k], s = t, com = full & ~t;
    while (s) { com &= nb[__builtin_ctz(s)]; s &= s - 1; }
    for (uint32_t c = com; c; c &= c - 1)
      if (com & ~nb[__builtin_ctz(c)] & ~(c & -c)) return 1;
  }
  return 0;
}


/* Look-ahead bound (-b), at the end of node x. tau(H) = M - s with s the largest sum of
   (|p| - 1) over disjoint sub-pieces, and tau >= T <=> s <= M - T. The pieces still to place lie inside the later
   nodes {x+1..}, disjoint from S = {0..x}, so s(final) >= s(S) + nu(future), where s(S) uses the pieces inside S only.
   With dm the largest free capacity of a later node: T mode, R more Q-edges form a graph of max degree <= dm, so
   nu >= ceil(R / (dm + 1)) (Vizing); Q mode, R more triples, each meeting <= 3 (dm - 1) others (linear), so a greedy
   matching has >= ceil(R / (3 dm - 2)) of them, each worth 2. Exact: it cuts only states whose every completion has tau < T. */
static int doomed(int x) {
  int R = N2 >= 0 ? N2 - nqedge : N3 - nchosen;
  if (R <= 0 || x + 1 >= M) return 0;
  int dm = 0; /* the largest free capacity among the later nodes bounds the future pieces' degrees */
  for (int y = x + 1; y < M; y++) if (cap[y] - used[y] > dm) dm = cap[y] - used[y];
  if (!dm) return 0; /* no room left: the placement fails on its own */
  int fut = N2 >= 0 ? (R + dm) / (dm + 1) : 2 * ((R + 3 * dm - 3) / (3 * dm - 2));
  int n = x + 1, need = M - (L + 1) + 1 - fut; /* refuted when s(S) >= need */
  if (need <= 0) { ndoom++; return 1; }
  if (n - need < 1) return 0;
  int Lsave = L;
  L = n - need; /* partition S into <= n - need pieces <=> s(S) >= need */
  gen_id = ++genc;
  ncalls++;
  int r = cover(full & ~((1u << n) - 1), 0);
  L = Lsave;
  if (r) ndoom++;
  return r;
}

static void emit(void) {
  nout++;
  for (int k = 0; k < nqedge; k++) {
    uint32_t t = qedge[k];
    int a = __builtin_ctz(t); t &= t - 1;
    fprintf(out, "%s%d-%d", k ? " " : "", a, __builtin_ctz(t));
  }
  for (int k = 0; k < nchosen; k++) {
    uint32_t t = chosen[k];
    int a = __builtin_ctz(t); t &= t - 1;
    int b = __builtin_ctz(t); t &= t - 1;
    fprintf(out, "%s%d.%d.%d", (k || nqedge) ? " " : "", a, b, __builtin_ctz(t));
  }
  fputc('\n', out);
}

/* Place the missing pieces (Q mode: N3 triples; T mode: N2 Q-edges). A piece needs a free incidence at each node
   and no node pair already sharing a piece (linearity). Nodes are finished in order: at node x, the pieces whose
   lowest node is x are chosen in candidate order, then x's remaining incidences become marks, paid from the slack
   (the number of marks, n1(H)). Each piece set is produced once; slack < 0 prunes (this cut
   is what makes the low-n1 rows of the window cheap). */
static int cstart[MAXM + 1];

static uint32_t basep[64];  /* the base pieces (Q-edges or triples), to verify a candidate automorphism */
static int nbasep;
static uint8_t perm[MAXM];
static uint32_t imgused;
static int16_t cidx[MAXM][MAXM][MAXM]; /* candidate index by nodes a < b (< c); a pair is [a][b][a] */

static uint32_t pmap(const uint8_t *g, uint32_t t) {
  uint32_t r = 0;
  while (t) { r |= 1u << g[__builtin_ctz(t)]; t &= t - 1; }
  return r;
}

static int is_piece(uint32_t t) {
  for (int k = 0; k < nbasep; k++) if (basep[k] == t) return 1;
  return 0;
}

static void aut_rec(int i) { /* automorphisms of the base, the first grpcap of them */
  if (ngrp >= grpcap) return;
  if (i == M) {
    for (int k = 0; k < nbasep; k++) if (!is_piece(pmap(perm, basep[k]))) return;
    memcpy(grp[ngrp++], perm, MAXM);
    return;
  }
  for (int j = 0; j < M; j++) {
    if (imgused >> j & 1 || cap[j] != cap[i]) continue;
    int ok = 1;
    for (int k = 0; k < i && ok; k++) ok = ((nb[i] >> k) & 1) == ((nb[j] >> perm[k]) & 1);
    if (!ok) continue;
    perm[i] = (uint8_t)j; imgused |= 1u << j;
    aut_rec(i + 1);
    imgused &= ~(1u << j);
  }
}

static int cand_index(uint32_t t) {
  int a = __builtin_ctz(t); t &= t - 1;
  int b = __builtin_ctz(t); t &= t - 1;
  return cidx[a][b][t ? __builtin_ctz(t) : a];
}

static void group_init(void) {
  ngrp = 0; imgused = 0;
  if (!grpcap) return;
  aut_rec(0);
  if (ngrp >= grpcap) nbig++;
  ngrpsum += ngrp;
  for (int i = 0; i < ncand; i++) {
    uint32_t t = cand[i];
    int a = __builtin_ctz(t); t &= t - 1;
    int b = __builtin_ctz(t); t &= t - 1;
    cidx[a][b][t ? __builtin_ctz(t) : a] = (int16_t)i;
  }
  static size_t gmapn;
  if ((size_t)ngrp * ncand > gmapn) gmap = realloc(gmap, (gmapn = (size_t)ngrp * ncand) * sizeof(uint16_t));
  for (int g = 0; g < ngrp; g++)
    for (int i = 0; i < ncand; i++) gmap[(size_t)g * ncand + i] = (uint16_t)cand_index(pmap(grp[g], cand[i]));
}

/* thr[d][g] for the placed set P of size d: 0xFFFF if g P = P, else the first entry of sorted(g P) that differs from
   P (it is larger, or P would have been cut). Appending i > max P leaves g's comparison unchanged when g(i) > thr:
   g(i) then sorts after the first difference. Only the other g are compared in full. */
static uint16_t (*thr)[4096 + 1];

static int least(void) { /* 0 if some automorphism maps the placed index set below itself */
  int e[64], d = npidx, i = pidx[d - 1];
  const uint16_t *prev = d > 1 ? thr[d - 1] : NULL;
  uint16_t *cur = thr[d];
  for (int g = 1; g < ngrp; g++) { /* row 0 is the identity (the first permutation found) */
    const uint16_t *mp = gmap + (size_t)g * ncand;
    int v = mp[i], t = prev ? prev[g] : 0xFFFF;
    if (t == 0xFFFF) { /* g P = P */
      if (v < i) { nrej++; return 0; }
      cur[g] = v > i ? (uint16_t)v : 0xFFFF;
      continue;
    }
    if (v > t) { cur[g] = (uint16_t)t; continue; }
    for (int j = 0; j < d; j++) { /* full comparison */
      int w = mp[pidx[j]], b = j;
      for (; b > 0 && e[b - 1] > w; b--) e[b] = e[b - 1];
      e[b] = w;
    }
    int c = 0;
    for (int j = 0; j < d && !c; j++) if (e[j] != pidx[j]) c = j + 1;
    if (c && e[c - 1] < pidx[c - 1]) { nrej++; return 0; }
    cur[g] = c ? (uint16_t)e[c - 1] : 0xFFFF;
  }
  return 1;
}

static void place(int x, int from, int slack) {
  int tmode = N2 >= 0;
  if (stop || aborted) return;
  while (x < M && used[x] == cap[x]) { x++; from = cstart[x]; }
  if (x == M) {
    if (tmode ? nqedge == N2 : nchosen == N3) emit();
    return;
  }
  for (int i = from; i < cstart[x + 1]; i++) {
    uint32_t t = cand[i], s = t;
    int xs[3], k = 0, ok = 1;
    while (s) { xs[k] = __builtin_ctz(s); s &= s - 1; if (used[xs[k]] >= cap[xs[k]] || (nb[xs[k]] & t)) ok = 0; k++; }
    if (!ok) continue;
    uint32_t save[3];
    for (int j = 0; j < k; j++) { save[j] = nb[xs[j]]; nb[xs[j]] |= t & ~(1u << xs[j]); used[xs[j]]++; }
    if (tmode) qedge[nqedge++] = t; else chosen[nchosen++] = t;
    pidx[npidx++] = i;
    if ((ngrp <= 1 || least()) && !has_f7() && !(incr ? refuted_new(t) : refuted())) place(x, i + 1, slack);
    npidx--;
    if (tmode) nqedge--; else nchosen--;
    for (int j = 0; j < k; j++) { nb[xs[j]] = save[j]; used[xs[j]]--; }
  }
  int r = cap[x] - used[x]; /* the rest of x: marks */
  if (r <= slack && !(bound && doomed(x))) {
    used[x] += r;
    place(x + 1, cstart[x + 1], slack - r);
    used[x] -= r;
  }
}

static int g6bit(const char *g, int bit) { return (g[1 + bit / 6] - 63) >> (5 - bit % 6) & 1; }

int main(int argc, char **argv) {
  if (argc < 4) {
    fprintf(stderr, "usage: dualgen M N3 T [-t N2] [-o K] [-i] [-b] [-l CALLS]\n");
    return 2;
  }
  M = atoi(argv[1]); N3 = atoi(argv[2]); L = atoi(argv[3]) - 1;
  for (int a = 4; a < argc; a++) {
    if (!strcmp(argv[a], "-t") && a + 1 < argc) N2 = atoi(argv[++a]);
    else if (!strcmp(argv[a], "-o") && a + 1 < argc) grpcap = atoi(argv[++a]);
    else if (!strcmp(argv[a], "-i")) incr = 1;
    else if (!strcmp(argv[a], "-b")) bound = 1;
    else if (!strcmp(argv[a], "-l") && a + 1 < argc) lazy = atoll(argv[++a]);
    else { fprintf(stderr, "unknown argument %s\n", argv[a]); return 2; }
  }
  if (M > MAXM) { fprintf(stderr, "M too large\n"); return 2; }
  full = (1u << M) - 1;
  stamp = calloc((size_t)1 << M, sizeof(uint64_t));
  memo = calloc((size_t)1 << M, 1);
  signal(SIGTERM, on_term);
  if (grpcap) {
    grp = malloc((size_t)grpcap * MAXM);
    if (grpcap > 4096) { fprintf(stderr, "-o K: K <= 4096\n"); return 2; }
    thr = malloc(sizeof *thr * 65);
  }
  static char line[512];
  while (!stop && fgets(line, sizeof line, stdin)) {
    size_t len = strlen(line);
    while (len && (line[len - 1] == '\n' || line[len - 1] == '\r')) line[--len] = 0;
    if (!len || line[0] == '>') continue;
    nin++;
    int n = line[0] - 63, want = N2 >= 0 ? M + N3 : M;
    if (n != want) { fprintf(stderr, "graph on %d vertices, expected %d\n", n, want); return 2; }
    memset(nb, 0, sizeof nb);
    memset(used, 0, sizeof used);
    memset(chosen, 0, sizeof chosen);
    for (int x = 0; x < M; x++) cap[x] = 3;
    nchosen = nqedge = 0;
    int bit = 0;
    for (int j = 1; j < n; j++)
      for (int i = 0; i < j; i++, bit++)
        if (g6bit(line, bit)) {
          if (N2 < 0) { /* Q mode: an edge of Q */
            nb[i] |= 1u << j; nb[j] |= 1u << i; cap[i]--; cap[j]--;
            qedge[nqedge++] = 1u << i | 1u << j;
          } else if (i < M && j >= M) { /* T mode: node i lies in triple j - M */
            chosen[j - M] |= 1u << i; cap[i]--;
          }
        }
    if (N2 >= 0) {
      nchosen = N3;
      for (int k = 0; k < N3; k++)
        for (int x = 0; x < M; x++) if (chosen[k] >> x & 1) nb[x] |= chosen[k] & ~(1u << x);
    }
    int bad = 0, room = 0;
    for (int x = 0; x < M; x++) { if (cap[x] < 0) bad = 1; room += cap[x]; }
    if (bad || room < (N2 >= 0 ? 2 * N2 : 3 * N3)) continue;
    nbasep = 0;
    if (N2 >= 0) for (int k = 0; k < N3; k++) basep[nbasep++] = chosen[k];
    else for (int k = 0; k < nqedge; k++) basep[nbasep++] = qedge[k];
    if (has_f7() || refuted()) continue; /* the base alone already has a partition into <= L pieces */
    npre++;
    ncand = 0;
    for (int a = 0; a < M; a++) {
      cstart[a] = ncand;
      if (!cap[a]) continue;
      for (int b = a + 1; b < M; b++) if (cap[b] && !(nb[a] >> b & 1)) {
        if (N2 >= 0) { cand[ncand++] = 1u << a | 1u << b; continue; }
        for (int c = b + 1; c < M; c++) if (cap[c] && !(nb[a] >> c & 1) && !(nb[b] >> c & 1))
          cand[ncand++] = 1u << a | 1u << b | 1u << c; /* <= C(22,3) = 1540 */
      }
    }
    cstart[M] = ncand;
    char *buf = NULL;
    size_t blen = 0;
    unsigned long long nout0 = nout;
    out = open_memstream(&buf, &blen);
    ngrp = 0; npidx = 0; basecalls = 0; aborted = 0;
    place(0, 0, room - (N2 >= 0 ? 2 * N2 : 3 * N3));
    if (aborted) { /* redo with the group */
      fclose(out); free(buf); buf = NULL; blen = 0;
      nout = nout0; nlazy++;
      out = open_memstream(&buf, &blen);
      group_init();
      npidx = 0; aborted = 0;
      place(0, 0, room - (N2 >= 0 ? 2 * N2 : 3 * N3));
    }
    fclose(out);
    fwrite(buf, 1, blen, stdout);
    free(buf);
  }
  fprintf(stderr, "dualgen M=%d N3=%d N2=%d T=%d %s-base: in %llu, base tau>=T %llu, out %llu, cover calls %llu%s", M,
          N3, N2, L + 1, N2 >= 0 ? "T" : "Q", nin, npre, nout, ncalls, stop ? " STOPPED" : "");
  if (grpcap) fprintf(stderr, ", aut: sum %llu, cut %llu, groups at cap %llu, redone %llu, doomed %llu", ngrpsum, nrej, nbig, nlazy, ndoom);
  struct rusage ru;
  getrusage(RUSAGE_SELF, &ru);
  fprintf(stderr, ", cpu %.2f s\n", ru.ru_utime.tv_sec + ru.ru_stime.tv_sec + (ru.ru_utime.tv_usec + ru.ru_stime.tv_usec) / 1e6);
  return 0;
}

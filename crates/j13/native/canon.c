/* Exact canonical form of a 3-graph for j13 (decomp.canon without pynauty): the incidence graph on n + m
 * nodes, vertex nodes and edge nodes coloured apart (two cells, vertices first), canonically labelled by
 * densenauty. out receives the n + m rows of the canonical graph, one 64-bit word each (n + m <= 64). */
#include "nauty.h"

int j13_canon(int n, int m, const int *edges, unsigned long long *out) {
  int N = n + m;
  if (N > 64 || N < 1) return -1;
  DYNALLSTAT(graph, g, g_sz);
  DYNALLSTAT(graph, cg, cg_sz);
  DYNALLSTAT(int, lab, lab_sz);
  DYNALLSTAT(int, ptn, ptn_sz);
  DYNALLSTAT(int, orbits, orbits_sz);
  static DEFAULTOPTIONS_GRAPH(options);
  statsblk stats;
  int w = SETWORDSNEEDED(N);
  nauty_check(WORDSIZE, w, N, NAUTYVERSIONID);
  DYNALLOC2(graph, g, g_sz, w, N, "j13_canon");
  DYNALLOC2(graph, cg, cg_sz, w, N, "j13_canon");
  DYNALLOC1(int, lab, lab_sz, N, "j13_canon");
  DYNALLOC1(int, ptn, ptn_sz, N, "j13_canon");
  DYNALLOC1(int, orbits, orbits_sz, N, "j13_canon");
  EMPTYGRAPH(g, w, N);
  for (int e = 0; e < m; e++)
    for (int k = 0; k < 3; k++) {
      int v = edges[3 * e + k];
      if (v < 0 || v >= n) return -2;
      ADDONEEDGE(g, v, n + e, w);
    }
  for (int i = 0; i < N; i++) {
    lab[i] = i;
    ptn[i] = 1;
  }
  if (n > 0) ptn[n - 1] = 0;
  ptn[N - 1] = 0;
  options.getcanon = TRUE;
  options.defaultptn = FALSE;
  densenauty(g, lab, ptn, orbits, &options, &stats, w, N, cg);
  for (int i = 0; i < N; i++) out[i] = (unsigned long long)cg[i];
  return 0;
}

# Spec tracker

The rules for this file are in the "Spec orchestration" section of `CLAUDE.md`.

## Overview

| Spec | Status | Created | Implemented | Main result |
|---|---|---|---|---|
| [Stable Plot curves](plot-stable-curves/plot-stable-curves.md) | Closed | 2026-12-15 | 2026-12-15 | No filled bands; curves stay the same when the view moves |

## Draft specs

None.

## Active specs

None.

## Done specs

- **Stable Plot curves (Closed):** egui_plot 0.39 filled dense lines as bands, and the DSHub thinning moved with the view. The fix turns off the bands, thins in fixed pixel columns (first, lowest, highest, last sample) and breaks lines at gaps, also in the Mini Plot.
  - Points that stay the same when the view moves by 0.1 %, 1 %, 10 %: 763 of 1137, 798 of 1128, 846 of 1025 → all.
  - Pixel columns with a wrong top or bottom, at 2001 and 50,000 samples: 392 and 313 of 760 → 0.
  - Line segments across a 30 s gap: 1 → 0.
  - 1 h, 8 traces of 72,000 samples, release: 3.1 ms as bands → 10.0 ms as true lines.
  - Open item: the `plot` and `dashboard` smoke scenes are not run (no rig).

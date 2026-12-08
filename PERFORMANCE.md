# Performance checks

The editor suite is excluded from ordinary `cargo test` runs. Run it alone so
unit tests do not compete for CPU time:

```sh
PERF_MACHINE=my-workstation cargo test --manifest-path core/Cargo.toml tests::perf::editor_performance_suite -- --ignored --exact --test-threads=1
```

Each elapsed-time row reports the median and min–max of nine measured samples.
Stateful workloads start from a fresh fixture for every sample. Timing ratios
and targets are advisory; only behavioral checks and exact fuel-accounting
checks fail the command. Fuel in this report covers interpreter charges along
the editor command path, not the Rust cost of buffer operations or rendering.

The TERMINAL section times the terminal emulator: what the parser, the
semantics and the grid read in a second, of plain text and of text full of
SGR; the way from a byte the program writes to the frame that shows it; the
snapshot of a terminal of 200 by 60. Its targets hold for a release build: add
`--release` to the command above.

Reports (`performance-cost.txt` and `performance-timing.txt`) are generated and
ignored by Git. Baselines are separate versioned files. After reviewing a run
on the intended reference machine, save its baseline explicitly:

```sh
PERF_MACHINE=my-workstation PERF_BLESS=1 cargo test --manifest-path core/Cargo.toml tests::perf::editor_performance_suite -- --ignored --exact --test-threads=1
```

Review and commit `performance-cost.baseline` and
`performance-timing.baseline`. Future runs with the same `PERF_MACHINE` label,
build profile, target and CPU count show deltas against those files. Baselines
are left untouched unless `PERF_BLESS=1` is set.

# A-Life FNV

A Rust code mod for **NVForever v0.10.1**. Six caravans, three patrols and three raiding parties travel between eight Mojave locations while the Courier is elsewhere. The simulation runs inside the game and has a standalone Rust demo.

**First experiment.** Follow party 0 out of Goodsprings. A raiding party is heading north from Primm. In the same opening hour another caravan has an escort on the Mojave Outpost–Nipton route. Compare their cargo after the two encounters.

[Implementation plan and engine findings](docs/PLAN.md) · [Simulation](src/lib.rs) · [NVForever adapter](src/guest.rs) · [Map](src/map.rs)

## What to expect

- The strategic model tracks shipments, stock, theft, traffic, patrol interventions and danger. It runs on elapsed game days, including time spent waiting and fast travelling.
- Nearby agents use the engine's demonstration visuals. Caravans look like covered wagons. Patrols and raiders both use squad markers. They follow straight segments between cell centers and can clip through scenery.
- This is a single-player test. No actor AI, physical combat, loot, real shop inventory, reputation or quest changes. NCR is the intended patrol faction, with no faction binding yet.
- Requires NVForever. The original FalloutNV executable and xNVSE cannot load this component. No game assets are included.

## Try it in NVForever

1. Use a separate test save. Install the built ZIP via MO2, or put just `codemod.toml` and `mod.wasm` in `codemods/alife-fnv/` under the NVForever home. For a development checkout, launch NVForever with `--codemod /absolute/path/to/A-Life-FNV` after building. Use one installation method at a time.
2. Enable **A-Life FNV | Mojave roads** under Code Mods. Review the requested permissions. Start outdoors near Goodsprings for the first run. After normal gameplay resumes, open the console.
3. Run `ALife_Status` to check registration and aggregate counters. With enough free slots, expect `12/12`. Run `ALife_Track 0` and `ALife_Track 2`. IDs 0–5 are caravans, 6–8 patrols and 9–11 raiders. The stock reading is the destination's simulated inventory.
4. Wait one in-game hour, leave menus and check again. From a fresh start the first caravan should have lost three units, the escorted one should still carry six and the patrol counter should have advanced. The numbers are the test even if the wagon has already left visual range.
5. Save, wait a day, resume play for a few seconds and check the totals. Reload the earlier save and verify that the earlier state returns. Enter an interior and return outside. Check for duplicate wagons or missing groups. See the [test matrix](docs/PLAN.md#in-game-acceptance-tests).

For removal, disable the mod and return to the pre-test save. The prototype stores its own state in the mod's save section. Do not assume a later experimental build will accept old snapshots.

## Build and verify

Use recent stable Rust via rustup, Git and the [v0.10.1 release](https://github.com/LootJunkieAzza/NVForever/releases/tag/v0.10.1) of fnvtool on PATH. The SDK dependency is pinned to that release's commit. Cargo may fetch a large Git history on first use.

```sh
rustup target add wasm32-wasip2
cargo test --locked
cargo run --locked --example mojave
fnvtool codemod build .
fnvtool codemod check .
fnvtool codemod package . --out ../alife-fnv.zip
```

On Linux, set `NVFOREVER_DATA` to the game's Data folder for the optional game-file comparison. The archive should have exactly two entries under `NVForever/CodeMods/alife-fnv/`. The generated Wasm and ZIP are build outputs.

For an optional integration test of the compiled component, run the following in a Python virtual environment from this directory.

```sh
python -m pip install wasmtime==51.0.0
python tests/guest.py
```

This test supplies synthetic NVForever imports. The quota warning and invalid-save error are intentional. It exercises the actual Wasm exports and console functions, but cannot check visuals, engine scheduling or real save files.

## Baseline

From a fresh simulation at day zero, the deterministic seven-day run gives these cumulative counts. Cargo is measured in abstract units. Repelled counts patrol interventions.

| Day | Delivered | Stolen | Repelled |
| ---: | ---: | ---: | ---: |
| 1 | 154 | 33 | 18 |
| 7 | 951 | 222 | 133 |

The day-seven snapshot is 1,137 bytes. The test suite also checks a full year of daily save round trips. In-game runs starting at a different point in the hourly supply cycle can diverge.

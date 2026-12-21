# A-Life FNV · 0.4.1

A Rust code mod for **NVForever v0.10.1**. Six caravans, three patrols and three raiding parties travel between eight Mojave locations. One caravan or patrol at a time can become a pair of NPCs walking along its current route.

[Implementation plan](docs/PLAN.md) · [Roadside encounters](src/guest/roadside.rs) · [Supplies](src/guest/roadside/supplies.rs) · [Shop deliveries](src/guest/shops.rs) · [Simulation](src/lib.rs) · [Map](src/map.rs)

## Test a roadside stop

1. Keep a disposable save from before the meeting. Replace the previous build with the new ZIP in MO2, or put just `codemod.toml` and `mod.wasm` in `codemods/alife-fnv/` under the NVForever home. Enable one copy and restart. Use `ALife_Status` to verify **0.4.1**.
2. Stand outdoors in the Mojave on fairly level open ground. If a party is already present, check its number. Use `ALife_End` and let the game run for a second to clear it. Run `ALife_Meet 0` and close the console to bring in a stationary trader and escort. Each group gets one encounter per road leg. Choose another unused caravan with water if necessary.
3. Activate the trader. **Trade opens dialogue** with purified water for 10 caps and stimpaks for 35. Buy water and compare your inventory, caps and `ALife_Track 0`. With a six-unit shipment, buying one leaves five for the destination. The direct sale should work even when status reports two aliases. An empty shipment can still sell medical supplies.
4. Check `ALife_Status`. **carried** means the trader holds the shipment. **manifest** means the live reference is still unknown. **partial** means at least one stack could not be confirmed. Direct purchases work in all three modes. Try the native barter option separately. The engine may filter the goods. Items you sell to temporary NPCs can disappear when the encounter ends.
5. On a disposable save, kill the trader and loot the body. Check that the purchased water is missing, the escort responds and the custom Trade prompt disappears. The trader has one personal stimpak in addition to shipment stock. Only goods and payments still awaiting transfer are added on death. If the trader is still an alias, aim at the body for a few seconds to help identify it.
6. Reload the pre-meeting save to test another outcome. On a save made during the encounter, the group resumes abstract travel with its reduced cargo. No actor handles, temporary shops or corpses are restored.

## Test shop deliveries

Use a separate save. **Off by default.** Run `ALife_Shops 1` after the simulation starts. The setting is saved. Real deliveries can add purified water to Chet in Goodsprings, Johnson Nash in Primm, Lacey at Mojave Outpost and Cliff Briscoe in Novac. Each shop can receive up to two bottles per arrival, capped at eight on hand. Multiple arrivals during one time skip share that two-bottle allowance per shop. The mod leaves prices and other goods alone.

You can check the lookup **before waiting**. Run `ALife_Deliveries 1` for Nash or `ALife_Deliveries 3` for Cliff. The command identifies the chest without adding goods. A chest ID indicates a candidate. A skip reason or scan count helps diagnose missing or conflicting records. The numbers here are shop slots, independent of party IDs.

1. Check `ALife_Deliveries` and `ALife_Track 1`. On a fresh simulation, party 1 leaves Mojave Outpost for Primm with six water and takes about 100 game minutes. On an existing save, check its current direction.
2. Wait two game hours and return to gameplay for a few seconds. Check `ALife_Deliveries` again. It shows cumulative bottle counts and the most recent attempt. The log lists each attempt. Check the recipient's barter menu when possible.
3. Check the selected shop again with its number. Buy a bottle from the shop, save and reload. The sale alone should never trigger another delivery. Only cargo accepted at the destination makes a shop eligible. A staged pass or walking past a storefront does nothing by itself.
4. `ALife_Shops 0` stops future transfers. Previously added bottles remain. Reload the pre-test save to undo them.

A missing merchant, unverified container, full shelf or failed transfer leaves the goods in the local supply pool. Shop totals measure confirmed container additions. They do not measure what the barter menu displays or what remains after vanilla restocks.

## Test a passing group

Run `ALife_Pass 1` in a clear stretch of terrain, then close the console. A quartermaster and NCR soldier should start on the approach side of your position, walk past and continue in the direction of the destination. Try activating the merchant as they pass and let them resume. Use `ALife_Pass 6` for a patrol or `ALife_Pass 8` for Legion scouts. Faction membership can affect hostility and crime. Keep a separate save.

| Party IDs | Assignment |
| --- | --- |
| 0, 2, 4, 5 | Independent road traders choose suppliers and customers. |
| 1, 3 | NCR supply runs serve Mojave Outpost–Primm and McCarran Gate–Novac respectively. |
| 6, 7 | NCR patrols cover those corridors. Party 6 starts with an Outpost–Nipton sweep. |
| 8 | Legion patrol between Nipton and Novac. |
| 9–11 | Raiders operate off-screen with map projections only. |

NCR patrols draw one supply unit at departure. An empty town leaves its departing patrol unable to reduce risk or repel abstract raids that leg. The soldiers can still fight in person. Existing saves rejoin assigned roads via connected towns. The routes are experimental gameplay assignments.

| Console command | Purpose |
| --- | --- |
| `ALife_Status` | Show version, party, mode, last request, actor states, available supplies and world totals. |
| `ALife_Track 0` | Check route, progress, cargo, local danger and destination stock for IDs 0–11. |
| `ALife_Meet 0` | Stage a stationary caravan, IDs 0–5. |
| `ALife_Pass 6` | Stage a passing caravan or patrol, IDs 0–8. |
| `ALife_Talk` | Request the trader dialogue. |
| `ALife_Buy 0` | Buy one water directly. Use `ALife_Buy 1` for one stimpak. |
| `ALife_Trade` | Request the engine's native barter screen. |
| `ALife_Shops 1` | Enable local water deliveries for this save. Use 0 to disable. |
| `ALife_Deliveries` | Check the setting, bottles delivered to each shop and last attempt this session. |
| `ALife_Deliveries 1` | Inspect a shop. Use 0 for Chet, 1 for Nash, 2 for Lacey and 3 for Cliff. |
| `ALife_End` | Retire the current encounter on the next gameplay tick. |

A moving alias may have left its original coordinates. Use the interaction key first to stop it. Console purchases check range against the last known position. A queued meeting needs gameplay ticks outside the menu. If a test fails, capture the full status line, NVForever version, location and relevant A-Life log lines.

## Limits of this build

- A player confirmed direct purchases, movement, loot and natural encounters in 0.3.0. The 0.4.0 test showed that the code mod could not ask for the merchant container directly. The revised lookup in 0.4.1 uses the vanilla vendor cell, chest ownership and editor IDs. A load order that replaces a merchant's barter container can break that association. The revised lookup and new actor queries still need live testing.
- The map uses straight lines between cell centers. Natural encounters now check for walkers on the next gameplay frame after streaming in at 3,200 units. The old walking cutoff was 1,400. A loaded neighboring cell can host the pair when a nearby static object identifies the correct grid square and world. Terrain, active combat, other encounters and cell availability can delay a swap. Local movement still depends on engine pathfinding.
- Water is strategic cargo. Stimpaks and caps belong to the encounter. A fall in carried water reduces the shipment, including losses to theft or native barter. Depositing extra goods never increases the shipment. A dead trader delivers nothing.
- A passage lasts up to roughly 75 seconds of active walking checks. Interaction pauses movement for about 12 seconds. Corpses retire after roughly two minutes outside combat, on departure, time jumps or dismissal. A killed trader loses the shipment. Survivor injuries and deaths are not permanent across legs.
- Single-player NVForever only. No game assets are included. The original FalloutNV executable and xNVSE cannot load this component.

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

This test supplies synthetic NVForever imports. The quota, invalid-save, timeout and rejected setup messages are intentional. It exercises the actual Wasm exports and console functions, but cannot check visuals, engine scheduling or real save files.

## Baseline

From a fresh simulation at day zero, the deterministic seven-day run gives these cumulative counts. Cargo is measured in abstract units. Repelled counts patrol interventions.

| Day | Delivered | Stolen | Repelled |
| ---: | ---: | ---: | ---: |
| 1 | 141 | 27 | 15 |
| 7 | 862 | 264 | 121 |

The day-seven snapshot is 1,302 bytes. The test suite also checks a full year of daily save round trips. In-game runs starting at a different point in the hourly supply cycle can diverge.

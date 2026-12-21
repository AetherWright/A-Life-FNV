# A-Life FNV · 0.2.1

A Rust code mod for **NVForever v0.10.1**. Six caravans, three patrols and three raiding parties travel between eight Mojave locations while the Courier is elsewhere. One nearby caravan at a time can stop to trade with you.

[Implementation plan](docs/PLAN.md) · [Roadside encounters](src/guest/roadside.rs) · [Simulation](src/lib.rs) · [NVForever adapter](src/guest.rs) · [Map](src/map.rs)

## Test a roadside stop

1. Use a separate test save. Replace the previous build with the new ZIP in MO2, or put just `codemod.toml` and `mod.wasm` in `codemods/alife-fnv/` under the NVForever home. From a development checkout you can instead launch with `--codemod /absolute/path/to/A-Life-FNV` after building. Use one installation method at a time.
2. Enable **A-Life FNV | Mojave roads**. The new `game.write` permission lets the mod request StartCombat on its own two actors in response to a hit or killing blow. Existing permissions include `content.define` for the cloned NPCs, faction and vendor, `ai.control` for their orders and `dialogue.write` for the trader's conversation.
3. Stand on open, level ground outdoors in the Mojave. Check `ALife_Status`. If a stop has already started, use the party ID it reports. Otherwise run `ALife_Meet 0`, close the console and give it a few seconds. This test command temporarily brings the selected wagon near you even if its simulated journey is far away.
4. Expect a **Road Trader** and **Caravan Escort**. With a full set of engine slots, the count changes from 12/12 to 11/12 proxies because the pair replaces one wagon. Use `ALife_Track 0` to check the cargo before trading. On an existing save, choose another caravan with cargo if necessary.
5. Activate the trader to request native barter directly. If nothing opens, stand close, run `ALife_Trade`, close the console and check `ALife_Status`. Use `ALife_Talk` for the separate road dialogue. Buy two purified waters, close the menu and run the same tracking command. A six-unit shipment should now have four. Check your inventory, caps and the guard's equipment.
6. Walk away or use `ALife_End`. The pair should retire and the wagon resume. Try loading a save made during the stop. The pair should be gone and the reduced cargo preserved. That caravan gets its next stop after departing the next town.

| Console command | Purpose |
| --- | --- |
| `ALife_Status` | Check encounter state, reference IDs, last failure, proxy count and world totals. |
| `ALife_Track 0` | Inspect one party's route, progress, cargo, local risk and destination supplies. IDs 0–5 are caravans, 6–8 patrols and 9–11 raiders. |
| `ALife_Meet 0` | Stage a test meeting for a caravan, once per leg. If another is active, returns its status. |
| `ALife_Trade` | Request barter with the current live trader within 450 units. |
| `ALife_Talk` | Request the road report dialogue with the same range and combat checks. |
| `ALife_End` | Force cleanup on the next gameplay tick. Avoid using this during combat unless debugging. |

If a stop fails, record the exact status text, location, NVForever version and any A-Life log lines. The pilot needs the engine to report nearby terrain and both loaded actors. A missing reference, incompatible base form, failed order or rejected dialogue should leave the party virtual.

## Defense check

On a disposable save, hit the trader once and check `ALife_Status` after closing the console for a second. The fighting flags are trader then escort. A request count is not proof of combat. If an actor remains idle after the initial StartCombat request, the mod tries a short attack order. After combat, survivors return to their previous duties. Reload before trying the guard separately. If the status stays at “locating party”, the game has yet to report both live actor references. If it stays at “ready”, the mod has not seen a matching interaction or attack.

## Scope

- Natural stops happen near a materialized wagon with suitable local terrain. The trader stays near the stopping point and the escort follows. The strategic journey and abstract raids pause for that caravan only. Route danger and shortages shape the road report.
- Purified water represents the shipment. After barter opens, a decrease in the trader's water can reduce the cargo. Selling items back cannot increase the shipment. Stimpaks, caps and the template's other belongings are local to this temporary shop. **Items you sell may disappear when the stop ends.**
- The trader and escort are temporary copies. The trader's death costs the remaining shipment, but the party may recruit a new pair next leg. There is no permanent NPC roster yet. Patrols and raiders still use markers. Caravans travel as wagons between encounters. Straight-line routes and terrain placement can clip scenery.
- Player testing of 0.2.0 confirmed visible equipment but found unresponsive dialogue and defense. The 0.2.1 changes have been tested against simulated imports only. Legacy strategic saves load with no prior stops. Keep a pre-test save for rollback.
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
| 1 | 154 | 33 | 18 |
| 7 | 951 | 222 | 133 |

The day-seven snapshot is 1,185 bytes. The test suite also checks a full year of daily save round trips. In-game runs starting at a different point in the hourly supply cycle can diverge.

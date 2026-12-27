# A-Life FNV · 0.19.1

Three Rust code mods for **NVForever v0.10.1**. Six caravans, three regular patrols and three raiding parties travel between eight original Mojave hubs. A fresh local bake enables up to four additional Ranger patrols across seven Ranger stations/Camp Golf (16 virtual parties total). Up to three caravans or patrols by default can become groups of two to six NPCs walking along their current routes; the cap is configurable.

[Implementation plan](docs/PLAN.md) · [Roadside encounters](src/guest/roadside.rs) · [Supplies](src/guest/roadside/supplies.rs) · [Shop deliveries](src/guest/shops.rs) · [Simulation](src/lib.rs) · [Map](src/map.rs)

## 0.19.1: fuel-budget hotfix

No bake format or save format change. If you already generated a 0.19.0
`roads.bin`, reuse it with the new clean ZIP instead of parsing your
whole load order again:

```sh
python3 mojave.py --reuse-roads multi-test/roads.bin \
  --template ALife-FNV-0.19.1.zip --out optimized-test
```

Replace all three installed components. **ALife_Status** reports
`initializing: ...` for a short time on first load. Road geometry,
atlas validation, regional links, actor catalog, geometry and world
restore/publish have separate work budgets. The atlas, immutable trails
and regional plan are cached within the Wasm instance for later save
loads; recorded walks remain per-save. Partial initialization cannot
overwrite a saved world. Hourly catch-up no longer shares a callback
with native handoffs and normal snapshot publication. The two
simulation layers retain the same strategic results and save schema.

The capacity-scale regression uses 85 synthetic plugins, all 21 lanes
at 1,536 points each, 512 graph nodes, 4,096 edges, 8,192 item IDs,
1,024 factions, 512 worldspaces, 384 regional links, 768 screened actors
and 768 geometry records. It asserts a 5-million-fuel ceiling per call
under the host's 10-million-fuel cap, including eight days of catch-up
and cached reload. It is a mock-host test, not a measurement of the
player's actual game. Reproduce with `tests/region_fixture.py ... --heavy`
and `tests/guest.py --fuel-stress` against the personalized core Wasm.

## 0.19: faction-aware formations and regional live encounters

Re-bake with your active load order using the new Python baker (atlas v4).
The earlier 0.18 graph still works for abstract simulation; only a fresh
0.19 bake contains the new actor selection and native regional geometry.

- The baker screens winning NPC_ definitions with explicit faction
  membership, repeated enabled non-enable-parent exterior placements,
  a generic role name, valid ACBS and level, no essential/quest/preset,
  script or inherited template data. It keeps up to 24 candidates per
  faction and 768 total, preferring plugin diversity. This is deliberately
  conservative, **not proof that any encountered NPC is clone-safe**.
  Uncertain bases, creatures, named leaders, and NPCs that exist only in
  leveled lists are excluded. ALife_Actors [index] lists screened candidates
  with plugin/local identity; the baker reports actor_candidates and live_edges.
- Ordinary NCR/Legion patrols and NCR convoy escorts mix verified candidates
  with their vanilla fallback; the quartermaster and special Ranger ranks
  keep established roles. Candidate sex, level, name and cloned equipment
  are retained via the existing NPC clone API. No original actor is moved.
  Classic variant selection is deterministic per slot; regional groups
  rotate among candidates per materialization. Missing candidates fall
  back to verified NCR/Legion soldiers or remain abstract for other factions.
- Up to one of the 24 regional duties can materialize at a time, and it
  counts against the **same** 1–4 live_party_limit. Group size is inferred
  from origin site size (2–5 freight members; 2–4 patrol members).
  Regional parties use baked NAVM edge samples, loaded-cell validation,
  native move/follow orders and a 2000-unit minimum start range. No distant
  WorldSim agents, no off-route straight-line fallback. If an edge lacks
  reliable geometry or a party cannot bind safely, it stays abstract.
  A live duty holds its original strategic record; movement, cargo losses,
  patrol completion and delivery are reconciled before retirement/save.
  Carriers offload only confirmed removed physical items into depot capacity
  at their actual destination. Survivors/corpses remain while nearby.
  Regional freight carriers do not yet have a separate trade UI.
- Merchant personal inventory accepts eligible mod/DLC-origin stackable
  ALCH, AMMO and MISC goods. Foreign stacks use a normalized
  plugin filename + six-digit local ID key, never a runtime FormID.
  Legacy FalloutNV.esm stock keys remain backward-compatible. The Road
  Exchange supports these stacks and restores exact quantities across slot
  changes; missing/ineligible saved items retire the shop with its prior
  manifest intact. Quest, equipped, non-playable, weapon/armor and
  restricted issue rules remain. Strategic production and freight still
  use the seven established commodity roles; arbitrary mod-item production
  and faction warfare are deliberately not introduced yet.
- Two settings: faction_variants controls screened actor selection,
  regional_live controls new regional materializations. Both default on.
  regional_simulation still pauses abstract traffic. The protected DLC
  policies below are unchanged.

## 0.18: procedural Mojave regional layer

A fresh 0.18 bake activates a bounded secondary regional simulation (no new
WorldSim handles, no background actor creation). The original live party
roster, native pathing, trade UI, quest gates and shop-delivery adapters are
retained. The new layer connects generated markets and outposts to their
neighbors and to the **same** eight legacy and seven Ranger depots. It does
not create a second copy of legacy hub stock.

- Up to 96 sites are derived from reachable city, settlement, camp, military
  and known-vendor markers. Transit-only markers remain valid paths. Size,
  production and consumption are deterministic model estimates based on
  stable form identity, marker type and nearby enabled actor/vendor evidence,
  not a claim about vanilla merchants or ownership.
- A fresh atlas v3 bakes at most 384 regional links through actual sparse
  marker-graph edges. Each link includes a checked chain (no straight-line
  shortcut). The regional layer does not ship between two legacy hub
  depots; the existing fleet handles those. Links near Quarry Junction
  and through the Outpost respect the existing clearance/gate policy.
- Up to 16 virtual freight consignments and 8 virtual patrol duties compete
  for goods. Each dispatch debits the source once; arrival credits only
  what fits. Patrol duties require an evidenced local faction, compatible
  route and supplies, and reduce the strategic travel delay on that link.
  Explicit NCR/Legion conflict limits regional exchange; other faction
  memberships are evidence, not declared hostility, ownership or conquest.
- Regional stocks and in-transit cargo share the existing atomic save
  snapshot. They are keyed by plugin filename/local ID (legacy hubs retain
  fixed identities). Re-baking preserves dormant stock and holds shipments
  whose link has disappeared. Restoring the route lets them resume; they
  are not teleported or discarded. The existing seven verified strategic
  commodities are used; the full item registry and generic persisted
  trade migration are still future work.
- In 0.18 procedural groups were virtual only (extended in 0.19). The existing
  nearby live party pool continues using the established 16 slots;
  regional dispatch does not yet create extra visible NPC formations.
  A configurable `regional_simulation` switch pauses regional duties
  and stock changes without deleting state. Old bakes remain usable but
  need regenerating to activate the regional layer. Regional catch-up
  processes at most six ten-minute steps per callback.

| Worldspace origin | Policy in 0.18 |
| --- | --- |
| Base WastelandNV (Mojave) | Active regional graph and existing live traffic |
| DeadMoney.esm | Protected; no regional or native A-Life traffic there |
| LonesomeRoad.esm | Protected; same isolation |
| HonestHearts.esm | Candidate; inventory explicit exterior faction placements, no simulation or spawns yet |
| OldWorldBlues.esm / any other world | Unmanaged; untouched until an explicit policy and navigation graph exist |

Policy follows the original worldspace identity, not a renamed EDID from a
later override. The baker records named faction memberships and counts for
the Mojave and Zion candidate worldspaces. These are proximity/placement
facts, not verified dynamic allegiance or quest state. The JSON faction_registry also lists observed NPC base identities per faction/world (not a safe spawn list). DLC faction identity
and base-game faction sightings are distinguishable by plugin/local ID.
No cross-world path, migration or invasion is currently invented; future
Zion migration should require an explicit, quest-gated connection and supply
access, and the protected worlds should remain excluded.

New commands: `ALife_Regional [site]` (stock, size and faction evidence),
`ALife_RegionalTraffic [duty]` (virtual manifests and patrols),
`ALife_Worlds [index]` (world policy and plugin-scoped faction evidence).
Use a separate live test save and re-run the baker with the active load order.

## 0.17: load-order-aware baking

The baker accepts multiple masters and plugins, resolves every TES4 MAST slot against the supplied load order, and merges the winning records before constructing the Mojave graph. Baked identities record the originating plugin and 24-bit local ID. NVForever resolves new exterior cells by filename, not by a baked runtime slot. DLC and mod-added items were indexed for future economies. The 0.19 merchant manifest adds durable foreign keys while preserving the base-master quartermaster role ABI and legacy saves.

## Settings and live-party lifecycle

Replace all three modules together. Existing world saves, survey records and shop settings are retained. A local 0.15 or newer ESM bake includes Ranger approaches, Quarry clearance references and verified commodity roles. An existing 0.15 roads.bin can be reused without rebaking. Older ALR2 files remain readable, and legacy v1 snapshots expand without resetting the original party positions, shipments, stock or timers. New Ranger slots stay unavailable if their stage route or NPC base is missing. Merchant stock is saved independently of the temporary live actors.

Open NVForever's **Settings > Code Mods > A-Life FNV** for these options:

| Setting key | Default | Effect |
| --- | --- | --- |
| `custom_trade` | On | Open the custom Road Exchange instead of the original dialogue/vanilla barter. |
| `debug_markers` | Off | Show diagnostic WorldSim wagons/capsules; the simulation itself does not need them. |
| `live_party_limit` | 3 (1–4) | Limit concurrent embodied formations; reducing the cap lets existing groups finish naturally. |
| `native_pathing` | On | Long-distance native move orders, extended as terrain loads. Close test commands retain diagnostic pathing. |
| `hub_stop_minutes` | 60 (0–120) | Live natural arrivals sandbox outdoors at the destination before departing; rounded up to ten-minute simulation steps. |
| `replacement_hours` | 24 (1–72) | Replace a party lost to leader death at its original route origin after this game-time delay. |
| `missing_map_notice` | On | Notify the player if no baked routes are installed. |

The regular simulation uses no WorldSim agent handles. In 0.16 the core also stops publishing distant positions to helper modules. It computes the nearby candidate window directly from the authoritative clock and baked routes, using a 12,288-unit warm window in the Mojave exterior (one explicit staged request can bypass that distance). No offscreen terrain queries or worker RPC are needed for normal gameplay. Debug markers alone use available engine slots, and a full global quota cannot stop the virtual simulation or native actor promotion. A-Life starts looking for safe positions and cells at 9,216 units (1.5 × 6,144), retains live groups within 12,288 units, and uses a margin before releasing distant groups. These are A-Life thresholds, not a query of the engine's actual visibility or streaming radius. Native orders target a forward road position near the edge of the available region. When a player follows traffic, the same actors can receive further goals without respawning. At a natural destination they unload verified cargo once, loiter, and if still live depart on their next leg. Interior visits are not implemented.

A destroyed party does not travel, deliver or participate in abstract raids until its scheduled replacement, which loads supplies from its source rather than creating a new free shipment. A dead leader signifies party loss; accounting for individual escort casualties across sessions is not yet implemented. Saving during a live pass resumes the abstract state, including replacement/dwell timers and reduced cargo; NPC references and individual corpses are not restored.

## Test distant approaches

1. Stand on an open stretch between Primm and Mojave Outpost. Keep a separate save. Use `ALife_Road 1` and `ALife_Track 1` to check route and direction.
2. Run `ALife_Approach 1` on an unused leg and resume play. This probes starts from 8,400 down to 2,400 units along the route. A missing loaded cell or insufficient road behind you may prevent staging.
3. Check `ALife_Status` for `approach start`, `road+native` or `native-heading` and the distance. Follow the group to determine whether it walks past and continues instead of stopping at a short waypoint. Actual visual pop-in still requires live-game testing.
4. Reload the pre-test save or wait for the next leg and watch for a `natural start`. Follow a natural caravan to its destination and check for `loitering at ...`. Wait about one in-game hour without dismissing the group. Check that the same actors depart, and that only one delivery occurred. A staged test does not credit a real hub arrival.
5. Set the live-party limit to 2 or 3 and stage two different unused parties; inspect the count in status, try interacting independently, and reduce the limit to 1. On a disposable save, test leader loss and inspect `ALife_Track` for the replacement timer. Turn diagnostic markers on and off to compare the abstract route.

## Procedural party roster

| Group | Actual members | Water shipment capacity |
| --- | ---: | ---: |
| Civilian caravan 0 | 2 | 6 |
| NCR supply 1 | 5 (quartermaster + 4 troopers) | 6 |
| Civilian caravan 2 | 3 | 9 |
| NCR supply 3 | 6 (quartermaster + 5 troopers) | 9 |
| Caravans 4–5 | 4 | 12 |
| NCR patrols 6–7 | 3 | — |
| Legion patrol 8 | 4 | — |
| Ranger patrols 12–14 | 3 Patrol Rangers each | — |
| Camp Golf patrol 15 | 1 Veteran Ranger + 3 Patrol Rangers | — |

Sizes derive deterministically from party identity; subsequent legs keep the same roster size. A generated formation uses unique private clones of the resolved faction templates, so guard matching and follow/combat orders work independently. Larger escorts use separate follow distances. Patrols and NCR supply escorts receive one water and one stimpak per member as personal kit on first observed actor binding. NCR members keep their cloned leveled gear; missing armor or weapons receive verified standard equipment as a fallback. Neither personal supplies nor extra escorts add trade cargo. The civilian trader carries strategic freight in addition to personal saleable inventory. Condition-aware weapons and armor trading, broader faction-based dynamic routes, live raiders, and persistent individual casualties remain future work.

## NCR logistics corridor and Ranger network (0.15)

- With a verified continuous route, convoys 1 and 3 run from Mojave Outpost to McCarran Gate and back. Before quarry clearance they must pass Nipton and Novac. The western option (Primm–Goodsprings–McCarran) becomes eligible only after both original placed Quarry Junction boss creatures are dead. Claws Out is unmarked: this checks its combat objective, not Chomps Lewis's reward dialogue. If a reference cannot be verified, the west remains closed. No quest or actor state is changed. After clearance, distance/profile cost, risk and traffic bias a deterministic choice at each terminal; the chosen route persists between intermediate stops and saves. Existing parties finish the current leg and rejoin at a hub, without teleporting. If no complete permitted baked corridor exists, the original local contracts remain available; no new western leg is permitted before clearance.
- At each hub, the convoy drops water into local reserves (target 20–24 based on nearby merchant and door evidence) or loads surplus. Operating accounts are separate from the player's trade menu: a hub pays 8 abstract caps per delivered water, and the convoy buys surplus at 6. Town economic income/expenses gradually normalize balances. Natural live deliveries are credited only for cargo physically offloaded; failed loading is refunded. Existing optional shop deliveries still consume town stock and are not another source of goods. Supplemental freight uses the same bounded abstract operating accounts with commodity-specific buy/sell prices, not vanilla merchant-cap synchronization or full dynamic pricing.
- Abstract convoys dwell for 60 game minutes at intermediate hubs; abstract Rangers stop for 30. Live arrivals use the configurable hub dwell. Camps remain outdoor stopovers. Veteran patrol 15 returns toward Camp Golf after several station legs; regular patrols 12–14 choose verified links based on risk, traffic, strategic junction/faction evidence, avoiding duplicate assignments. Lost groups follow the usual replacement delay. Station-specific quest gating and persistent individual casualties remain future work.
- The new Ranger route extension (ARGR v1) contains named markers and verified NAVM trails. The 0.15 baker chooses nearby station approaches in shared safe navmesh components (maximum 12,288 units horizontally and 1,536 vertically), rather than relying on the single closest triangle. Offsets, component size and legacy-hub reachability are reported; these are approaches, not guaranteed station interiors. Missing or invalid station routes never fall back to a line across terrain. Regular groups start at Alpha, Charlie and Echo if those stations have usable links. The veteran starts at Golf. Station travel duration derives from baked path length. Equipment is cloned from locally resolved vanilla NPC bases; the patrol/ combat armor and veteran helmet are verified local records. The fallback equipment IDs were cross-checked against [Ranger patrol armor](https://falloutnewvegascommands.com/armor/ncr-ranger-patrol-armor) and [Ranger combat armor](https://gamestegy.com/fallout-new-vegas/wiki/1536/ncr-ranger-combat-armor); the baker still verifies actual record type in your master.
- Inspect `ALife_Track 1` and `ALife_Track 3` for objective, route, Quarry clearance, hub pickup/drop totals and operating caps. Inspect `ALife_Track 12`–`15`, and `ALife_Road 10`–`20` for station links. `ALife_Approach 15` requires you to stand along its current baked route with enough road behind you. Natural encounters are the best playthrough test. No additional live-party quota is added; all slots share the same bounded live pool.

## 0.16 strategic freight ledger

The Rust simulation owns a bounded `BTreeMap<Commodity, u16>` for each of 15 depots and six caravan shipments. The save stores the semantic commodity and a verified **local** FalloutNV.esm form ID, never a temporary actor ID. The original water array and per-party water count remain compatibility mirrors; old v1 saves migrate their existing quantities exactly. The baker's AFID roles provide the optional catalog; the guest verifies type, local identity, and quest/non-playable flags on load. Unbaked installations remain water-only. Existing saves with a catalog do not reseed their stock on load. Missing/unresolved supplementary forms do not get added.

| Commodity | Initial abstract policy |
|---|---|
| Purified water | Existing production, reserves and 6–12 water capacity |
| Stimpaks | General aid, supplied primarily at major hubs |
| 9mm ammunition | Civilian caravans, supplied at Goodsprings/Primm/Novac |
| 5.56mm and AP ammunition | NCR supply convoys, supplied at McCarran/Outpost/Camp Golf |
| Caravan lunches | General food supply |
| Weapon repair kits | General maintenance supply |

These production, consumption, reserve, pricing and hold-size profiles are tuning assumptions, not data inferred from vanilla merchant stocks. New commodities seed **depots** on first discovery; freight loads on subsequent hub departures and replacement. Each type has a bounded hold and depot cap; surplus is withdrawn once, delivery credits only available capacity, and the existing NCR operating accounts pay for goods. Civilian route scores include a modest commodity demand/surplus hint. NCR and Ranger patrols withdraw available food and standard rifle ammo at stops; water continues to determine legacy readiness, and these abstract allocations do not replace individual actor kits. Abstract raid losses and destroyed parties reduce cargo; replenishment requires new depot withdrawals.

Live caravans add the strategic stacks once to the actual actor, observe inventory reductions (including player purchases), and subtract remaining cargo from the saved personal merchant manifest. Player sales into the actor increase personal holdings, not freight. At a natural hub, only physically removed stacks credit the depot; failed new loading is refunded. If a saved form no longer resolves or a physical first bind is refused, unavailable units are recorded as manifest losses rather than phantom deliveries. Military armor/weapons remain separate restricted issue. Prices in the custom exchange are unchanged. Static shop delivery remains water-only; multi-good shop refresh and true faction ownership/production are later work.

- `ALife_Logistics`: commodity totals loaded/delivered/lost (including purchases and refused physical bind), produced and consumed.
- `ALife_Logistics 0` through `14`: inventories by stable hub index; use `ALife_Track` to see route names and actual freight.
- `ALife_Modules`: counts logical role populations plus the current near-player projection count. Expect zero normal WorldSim agents.
- Keep backups: old versions ignore the supplemental ledger on downgrade.

## NCR quartermasters

Ranger Jackson's supplies from [Can You Find It in Your Heart?](https://www.gamebanshee.com/falloutnewvegas/walkthrough/canyoufinditinyourheart.php) inspire the military stock (service rifle, AP ammunition, caravan lunches, repair kits); standard uniforms and helmets are represented as reserved issue. Counts are mod balance choices, not a copy of a quest reward. Troopers retain native leveled equipment wherever possible.

| Initial issue (on new party, if the base forms resolve) | Party 1 | Party 3 | Trade |
| --- | ---: | ---: | --- |
| Standard 5.56mm | 72 | 96 | Yes |
| 5.56mm AP | 36 | 72 | Yes |
| Caravan lunches | 8 | 10 | Yes |
| Weapon repair kits | 3 | 4 | Yes |
| Stimpaks | 6 | 8 | Yes |
| Trooper uniforms | 2 | 3 | No |
| Trooper helmets | 2 | 3 | No |
| Service rifles | 1 | 2 | No |

The quartermaster carries reserved stock as actual actor inventory, not a trade row. The custom market excludes weapons/armor; the mod never opens native barter for NCR supply convoys (even with custom_trade off, use legacy dialogue to buy water/stimpaks). Other engine/mod scripts are outside this guarantee. Check `ALife_Track 1` for total reserved issue pieces after binding; `ALife_Status` shows live group size. Test looting only on a disposable save. Counts of issued equipment (including zero) are kept separately in the persistent manifest, not item condition. A new consignment is created on a genuinely new/replacement party; a 0.12 manifest receives one military supplement without resetting remaining caps or existing goods. Water capacity is unchanged; other commodities have separate bounded capacities and can now also be lost in abstract raids.

## Generate routes from FalloutNV.esm

If you already baked with 0.8.0, reuse the result from the same game master:

```sh
python3 mojave.py --reuse-roads road-test/roads.bin --template ALife-FNV-0.19.1.zip --out traffic-test
```

Install the generated local ZIP in `traffic-test`. Older bakes retain their existing data. A 0.15 or newer bake is needed for the corrected Ranger approaches; the existing AFID form catalog supplies the commodity identities. Older bakes remain usable. A mod without any baked lanes logs a warning and optionally shows a message at save load.

The standard ZIP runs with automatic navigation and saved walks. To customize it, put a clean `ALife-FNV-0.19.1.zip` and [mojave.py](tools/mojave.py) in the same directory. With Python 3.11 or newer, run this there, replacing the path with your own game master.

```sh
python3 mojave.py "/path/to/Data/FalloutNV.esm" --template ALife-FNV-0.19.1.zip
```

This only reads your plugins. It writes a local graph, a compact road file and **`generated/ALife-FNV-0.19.1-local.zip`**. Install that ZIP instead of the template. No Rust, fnvtool or Python packages are needed for this method. Keep the output local. New runs reuse those output names. A zero-lane run produces no new ZIP. Check the printed filename before installing.

- `ALife_Road 1` should say **baked** if the Primm–Outpost route was found. A **recorded** walk wins over baked data on that save. Missing original lanes use **automatic** navigation; missing Ranger lanes stay disabled. Testing a staged pass too far from a baked route also uses automatic navigation.
- Check the generator's `stats` and `Missing lanes` lines. A partial bake is allowed. `generated/mojave.json` lists marker coordinates, anchors, nearby edges, the eight hub matches and results for the ten travel lanes. The ten original lanes still support caravans and regular patrols; eleven optional station links have a separate validation path. The new atlas is an additional compact, versioned data block; inspect it using `ALife_Atlas` and `ALife_Atlas 0`. The JSON records marker/cell IDs, anchored positions, icon types, sparse links and network distance to the nearest confirmed hub. Unconnected components have no assigned hub (255 in JSON). Road profiles record length, cumulative climb/descent, maximum sampled grade and approximate painted-road share. The baker indexes Aid, Ammo and Misc IDs from all supplied plugins; vanilla identities still drive the persistent inventory checkpoints. Version 2 of the atlas adds components, graph cut-nodes/cut-edge endpoints, and per-marker cost and next hop toward each confirmed hub. These are strategic shortcuts, not guaranteed physical road bridges or new live routes. Counts and reference IDs of nearby enabled, explicitly factioned exterior NPCs, four known merchant bases and linked exterior doors are recorded as proximity evidence only (within 4,096 horizontal units and 512 vertical units, assigned to the nearest snapped marker). Interior actors, inherited faction membership, quest conditions, ownership and door destination/navmesh accessibility are not established by this analysis. Runtime uses bounded counts, graph catchment distances and verified lane profiles; the JSON keeps the evidence IDs for review.
- The baker also reports verified local form IDs for known NPC, faction, consumable, ammunition, armor, weapon and quest roles. The runtime resolves those IDs against FalloutNV.esm and checks record types; unresolved roles use existing fallback lookups. The role catalog is deliberately narrow and remains tied to vanilla origin IDs. The graph sees supplied DLC and mod overrides, but cannot predict quest-enabled obstacles or dynamic roadblocks. Recheck bridges, fences and gates in game. Keep a separate test save.

### Bake the actual active load order

Do not select every file in Data indiscriminately. Supply the same active files in the same order as NVForever. The base file must be first. For a short list, repeat `--plugin`; paths can point to separate mod-manager directories:

```sh
python3 mojave.py "/path/to/Data/FalloutNV.esm" \
  --plugin "/path/to/Data/DeadMoney.esm" \
  --plugin "/path/to/Data/HonestHearts.esm" \
  --plugin "/path/to/Data/MyMojavePatch.esp" \
  --template ALife-FNV-0.19.1.zip --road-first --out multi-test
```

The example assumes those plugins are active and in that order. For a full order exported to a text file, use one plugin filename per line:

```sh
python3 mojave.py "/path/to/Data/FalloutNV.esm" \
  --load-order "/path/to/plugins.txt" \
  --template ALife-FNV-0.19.1.zip --road-first --out multi-test
```

Use an **ordered** export (not a merely alphabetical list). If any entries begin with `*`, the script includes only starred entries; otherwise all listed entries are used. Comments beginning with # or ; are ignored. FalloutNV.esm is inserted first if omitted. The default lookup directory is the base master's directory; use `--data-dir` for a different merged Data directory. Missing or ambiguous filenames, duplicate plugins and dependencies appearing after dependents cause an error. No mods are silently enabled or auto-sorted.

- The winning records supply WastelandNV cells, map markers, NAVM links, LAND road paint, item types, faction memberships and nearby exterior placements. Deleted records remove old facts; initially disabled markers/navmeshes do not contribute routes. Non-Mojave worldspaces are listed, but do not yet get autonomous parties or baked routes. A single-master run and older ALR2 files remain supported.
- The JSON adds a `plugins` manifest (master dependencies, file sizes and SHA-256 hashes), `worldspaces` inventory and `item_catalog` (plugin/local ID, last winning plugin, editor ID and record type). Graph numeric IDs use the manifest index in the high byte. Do **not** save those numeric IDs as durable identities across different bakes. Use filename + local ID. The compact ALP1 header carries that mapping to the Wasm guest.
- `ALife_Atlas -1` lists the baked order and availability. `ALife_Atlas` reports how many plugins were included; individual node reports identify marker and cell by origin filename and local ID. If a baked plugin is not loaded, the guest ignores the combined bake and falls back to saved surveys/automatic navigation. The current API cannot fully enumerate the engine's plugin order or compare file hashes; **re-bake after changing the active load order or plugin files**, even if the names are unchanged. Previously recorded walks retain priority until cleared manually.
- Added markers enrich atlas/logistics evidence. The existing fixed hub and party network still governs live dispatch. A mod-added Mojave settlement can join the procedural regional network when it meets site and verified graph criteria; a DLC worldspace does not automatically get its own traffic. Persistent trading of DLC/mod items, additional active worldspaces and dynamic faction territory remain future work.

### Let caravans cut across gentle terrain

Use the updated script with the clean 0.19.1 ZIP. The default keeps passing lanes and retries rejected ones. For example, road 8 is Jacobstown–Goodsprings. Each retry prints the measured reason for rejection and the route it tried. `attempts` in the JSON keeps those details.

To try the new road preference on **all ten** lanes while keeping the first build, run this separately.

```sh
python3 mojave.py "/path/to/Data/FalloutNV.esm" --template ALife-FNV-0.19.1.zip --road-first --out road-test
```

This gives road paint the strongest preference. A caravan can cross gentle dry ground to rejoin a road further along. The generator rejects off-road faces or transitions steeper than 25 degrees in this mode. That can exclude a lane the original mode accepted. Compare the two runs before installing. The estimated paint percentage measures how much of the navmesh path is on triangles whose centers sampled road textures. It cannot measure pavement built from placed objects, player traffic or actual encounter frequency.

## Install and check the split

Replace the earlier build and keep a separate test save. For MO2, install the ZIP with its three folders under `NVForever/CodeMods/`. For manual installation, copy those three folders into the **lowercase** `codemods/` directory in your NVForever home. Each folder should contain one manifest and one Wasm file; the core also contains config.toml. Use one installation method.

Enable all three in NVForever and review the permissions. New mods start disabled. Restart the game after changing the set of modules. Load the save, close the console for a couple of seconds and run **`ALife_Modules`**. With no encounter active, expect `Caravans/core 6 virtual | Patrols 3 virtual | Raiders 3 virtual`.

| Folder | Responsibilities | Permissions to check |
| --- | --- | --- |
| `alife-fnv` | Caravans, simulation, saves, roads, commands, live NPCs and deliveries | `interop.call`, `config`, `ui`, `ui.menus` (review all manifest permissions) |
| `alife-patrols` | Reserved helper for future faction patrol features | `events`, `world.sim`, `interop.export` |
| `alife-raiders` | Reserved helper for future raider features | `events`, `world.sim`, `interop.export` |

Both helpers require this exact version of the core. In the shipping build they are compatibility shells; the core owns the complete strategic world and nearby native promotion. No distant projection RPC is sent, even if the helpers are enabled; disabling or losing their connection does not stop simulation. The old diagnostic feature retains the previous split proxy path for regression testing. WorldSim permission in the core supports optional debug markers and cleanup only. The strategic roster still has the same 16 stable slots; it is not a dynamic faction-army roster yet.

**Patrol test.** On an unused leg outdoors, run `ALife_Pass 6` and resume play. Once the soldiers start walking, check the live count in `ALife_Status`. The logical role population in `ALife_Modules` remains unchanged; its nearby view count excludes held groups. Use `ALife_End` to resume the abstract leg. Try `ALife_Track 9` for a raiding party. Save and reload, then check a known recording with `ALife_Road 1` if you surveyed Primm–Outpost. Completed roads and shipments use the same save keys as 0.5.0.

## Test quest gates

**Off by default.** After testing patrols, use `ALife_Gates 1` outside an encounter and resume gameplay. This save now ties supply caravan 1 and patrol 6 to Ranger Jackson's *Can You Find It in Your Heart?* The parties pause in place and keep their existing cargo until the road is clear (stage 35) or the reward is collected (40). Stage 66 keeps the route locked. Missing quest data allows traffic. No quest stages are changed.

Use `ALife_Gates` to inspect the stage, `ALife_Track 6` for the patrol and `ALife_Gates 0` to turn off the rule. With both parties locked and no active encounter, expect 5 caravans, 2 patrols and 3 raiders. Changes during an encounter take effect when it ends. NCR parties 3 and 7 stay available as controls.

## Test road navigation

Check `ALife_Status` after returning to gameplay. Roads without a survey or a baked lane use automatic navigation.

**Quick check.** Stand near a bend along the Mojave Outpost–Primm highway. Use `ALife_Track 1` to check the NCR supply caravan's direction, then `ALife_Pass 1`. Resume gameplay. Use `ALife_Status` when the group appears. Watch the leader take the bend, trade partway through and let the escorts catch up. A group can meet you once per leg. For a natural pass, leave the party unstaged.

| Walking status | How the mod chose the path |
| --- | --- |
| `road+native` | A recorded or baked route supplies a forward target; the engine chooses the walking path. |
| `native-heading` | Native pathfinding toward a target on the fallback town-to-town heading. |
| `baked+mesh` or `baked` | The local ESM supplied the route. |
| `recorded+mesh` or `recorded` | The road you walked supplies the turns. |
| `road+mesh` or `road` | Nearby road objects suggest a local stretch. Check whether the leader stays on the pavement. |
| `navmesh` | The game found a walkable path in the travel direction. It may cut across open country. |
| `terrain` | The path query returned no points. The mod checked the ground along the approach and requested a direct walk. |

The `+mesh` suffix indicates that the host supplied navigation points. An explicit error, a truncated path or an unsafe detour can prevent the spawn. Check the status line and location if a crossing fails. Automatic road detection is local. A long bend well away from a town-to-town line can miss the natural encounter radius.

### Teach the map a road

For the full Outpost–Primm run, start on the road near either town. Enter **`ALife_Record 1`** and walk or run the route you want the parties to use. Check `ALife_Road 1` along the way. At the other end use **`ALife_Record -1`**, check for “Survey complete” and save the game. Every party using road 1 now shares the recorded geometry in either direction. Active groups keep their current target until replanning. Travel time, shipments and encounter limits stay the same.

- Start and finish within 7,200 horizontal units of each town's simulation center. Stand on the intended route when starting and finishing. Recorded endpoints on different roads may be separated within a town.
- Use `ALife_Record -2` to cancel. Waiting, fast travel, leaving the Mojave, gaps over 1,250 units or reloading can discard an unfinished recording. Previous completed roads survive. To replace a road, record it again and finish successfully.
- To test a recorded bend use `ALife_Pass 1` near the middle of that road on a fresh leg. A staged pass far from the recording uses automatic navigation. To check actual map travel, stand at the bend without using `ALife_Pass`.
- Use `ALife_Track` with a **party number** to see its current **road number**. The numbers are independent. For example, party 6 can use road 1.

| Road | Endpoints | Road | Endpoints |
| --- | --- | --- | --- |
| 0 | Goodsprings – Primm | 5 | Novac – McCarran Gate |
| 1 | Primm – Mojave Outpost | 6 | McCarran Gate – Nellis Approach |
| 2 | Mojave Outpost – Nipton | 7 | McCarran Gate – Jacobstown |
| 3 | Primm – Nipton | 8 | Jacobstown – Goodsprings |
| 4 | Nipton – Novac | 9 | Goodsprings – McCarran Gate |

## Road Exchange — test the custom bilateral trade screen

This interface is inspired by the feel of wasteland bargaining: the player's pack and the trader's inventory sit side by side, with a separate proposed exchange below. It uses NVForever's retained modal UI, not the vanilla barter screen or a reproduction of another game's artwork.

1. Enable the new `ui.menus` permission and keep `custom_trade` enabled in Code Mods settings. Meet a living caravan merchant, naturally or using `ALife_Meet 0` on an unused leg outdoors. Let the actors bind. Activate Trade (or use `ALife_Trade` within reach).
2. Select one of your stacks and use **Offer +1 / +5**. Select a trader stack and use **Request +1 / +5**. Both sides show their unit prices, remaining unreserved quantities and actual caps. Select a line in the bottom offer lists to return one unit. Clear offer cancels the proposal.
3. The balance says how many caps you or the merchant must pay. Nothing moves on selection. **Complete exchange** verifies current inventory, pricing and both cap balances, debits and credits real stacks and updates cargo. Inspect the inventory and `ALife_Track 0` before and after. The caps go to or from that merchant, not an invented purse.
4. Escape / the close button discards an unconfirmed proposal. Try opening the next merchant and verify no previous selections carry over. Immediate death/combat, dismissal, disabling the setting or reloading closes the panel. If a live ref is not found or the UI cannot open, the direct purchase dialogue remains available.
5. On a disposable save, sell some ammunition or scrap and buy water. The ledger displays actual on-person inventory at snapshot time; the current offer is revalidated on commit. In the event of a failed mutation, the transaction attempts verified compensation. If compensation itself fails, the menu closes and asks you to reload the test save.

Only stackable Aid, Ammo and Misc records with a positive price are listed (up to 96 matching stacks per side, scanning up to 512 inventory entries). Quest items, non-playable records, equipped forms, weapons and armor are deliberately excluded; the pinned API provides stack counts but not individual instance/condition transfers. Initial pricing keeps 10 caps for water and 35 for stimpaks; other ask prices are 125% of base value, rounded down, and the player receives 60% of that ask (at least one cap). No reputation/Barter skill modifiers or dynamic supply-and-demand yet. Purchases reduce matching strategic freight first; selling goods to the caravan does not mint strategic cargo. Eligible base-master goods and caps now persist in a per-caravan manifest through dematerialization and saves. The custom exchange accepts only verified base-master stackable goods; DLC/mod-added items and individual equipment instances remain outside trading. A separate count-only military reserve persists the verified NCR armor, helmet and rifle roles. Strategic cargo remains separate from extra personal goods, including water. Inventory is checkpointed on successful exchange, direct purchase, save and retirement; the next embodiment restores exact counts instead of re-seeding the purse. Restoring stock that can no longer be verified refuses the encounter and retains the manifest. A failed checkpoint logs a warning and retains the last verified snapshot. Lost leaders discard their manifest; replacements start fresh. There is no automatic replenishment of personal stock yet, and abstract robberies still affect strategic cargo rather than personal goods. No cross-list drag/drop because the host supports drags only within a single grid.

Use `ALife_Talk` for the original road-information and single-unit purchase dialogue. Toggle `custom_trade` off for old activation and civilian-only native barter behavior. NCR quartermasters only offer direct water/stimpak dialogue in this mode. The custom screen layout/input still needs live-engine verification; test at your normal resolution.

## Test a roadside stop (legacy/direct dialogue)

Set `custom_trade` off for the original activation behavior, or use `ALife_Talk` to open the dialogue rather than the Road Exchange.

1. Keep a disposable save from before the meeting. Use `ALife_Status` to verify **0.19.1**.
2. Stand outdoors in the Mojave on fairly level open ground. If a party is already present, check its number. Use `ALife_End` and let the game run for a second to clear it. Run `ALife_Meet 0` and close the console to bring in a stationary trader and escort. Each group gets one encounter per road leg. Choose another unused caravan with water if necessary.
3. Activate the trader. **Trade opens dialogue** with purified water for 10 caps and stimpaks for 35. Buy water and compare your inventory, caps and `ALife_Track 0`. With a six-unit shipment, buying one leaves five for the destination. The direct sale should work even when status reports two aliases. An empty shipment can still sell medical supplies.
4. Check `ALife_Status`. **carried** means the trader holds the shipment. **manifest** means the live reference is still unknown. **partial** means at least one stack could not be confirmed. Direct purchases work in all three modes. Try the native barter option separately on a civilian merchant. NCR supply deliberately uses only the custom trade ledger or direct dialogue. Eligible stackables from baked plugins and caps are checkpointed, but goods outside that scope can still disappear when the encounter ends.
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
| `ALife_Gates` | Inspect the Outpost quest rule. Use 1 to enable or 0 to disable. |
| `ALife_Modules` | Check world-sim ownership, active counts and errors. |
| `ALife_Status` | Show version, party, mode, last request, actor states, available supplies and world totals. |
| `ALife_Track 0` | Check route, progress, cargo, local danger and destination stock for IDs 0–11. |
| `ALife_Road 1` | Check road, stored distance, recording progress and baked profile. |
| `ALife_Atlas [node]` | Inspect counts, components/cuts, or a numbered marker, its links, nearest confirmed hub/next hop and exterior faction/door evidence. |
| `ALife_Record 1` | Start recording road 1. Use -1 to finish or -2 to cancel. |
| `ALife_Meet 0` | Stage a stationary caravan, IDs 0–5. |
| `ALife_Approach 1` | Test a distant approach on the party's current road, IDs 0–8. |
| `ALife_Pass 6` | Stage a passing caravan or patrol, IDs 0–8. |
| `ALife_Talk` | Request the trader dialogue. |
| `ALife_Buy 0` | Buy one water directly. Use `ALife_Buy 1` for one stimpak. |
| `ALife_Trade` | Open the Road Exchange with the nearest living merchant; if disabled, request vanilla barter. |
| `ALife_Shops 1` | Enable local water deliveries for this save. Use 0 to disable. |
| `ALife_Deliveries` | Check the setting, bottles delivered to each shop and last attempt this session. |
| `ALife_Deliveries 1` | Inspect a shop. Use 0 for Chet, 1 for Nash, 2 for Lacey and 3 for Cliff. |
| `ALife_End` | Retire all current encounters on the next gameplay tick. |

A moving alias may have left its original coordinates. Use the interaction key first to stop it. Console purchases check range against the last known position. A queued meeting needs gameplay ticks outside the menu. If a test fails, capture the full status line, NVForever version, location and relevant A-Life log lines.

## Limits of this build

- A player confirmed purchases, movement, loot and natural encounters in 0.3.0 and a delivery to Nash in 0.4.1. Other vendor associations depend on the load order. The 0.19.1 module, trade, Ranger and lifecycle tests use synthetic host data. Real navmesh, road object placement, bridges and NPC behavior still need a live test.
- On roads without a survey or bake, map travel uses straight lines. A-Life attempts NPC placement at 9,216 units. Natural groups need safe ground, an available cell and enough approach distance. No placeholder is drawn while waiting unless diagnostic markers are enabled. Late arrivals try to start upstream. The encounter can be skipped if no suitable approach is available. Actual visibility depends on the engine, terrain and settings.
- Water is strategic cargo. Stimpaks and caps belong to the persistent merchant stock. A fall in carried water reduces the shipment, including losses to theft or native barter. Depositing extra goods never increases the shipment. A dead trader delivers nothing.
- Live native crossings do not have a fixed walking timeout; short diagnostic paths retain the older limits (75 seconds close, 240 seconds distant). Interaction pauses movement for about 12 seconds. Corpses retire after roughly two minutes outside combat, on departure, time jumps or dismissal. A killed trader loses the shipment. Leader losses have persistent party replacement timers; survivor injuries and individual escort deaths are not permanent across reloads or replacements.
- Single-player NVForever only. No game assets are included. The original FalloutNV executable and xNVSE cannot load this component.

## Build and verify

Use recent stable Rust via rustup, Git and the [v0.10.1 release](https://github.com/LootJunkieAzza/NVForever/releases/tag/v0.10.1) of fnvtool on PATH. The SDK dependency is pinned to that release's commit. Cargo may fetch a large Git history on first use.

```sh
rustup target add wasm32-wasip2
cargo test --workspace --locked
cargo run --locked --example mojave
python -m unittest tests.test_mojave
python tools/package.py
```

On Linux, set `NVFOREVER_DATA` to the game's Data folder for the optional game-file comparison. The packaging script requires Python 3.11+, builds and checks the three modules and their load order, then writes a verified seven-file ZIP to the parent directory. The generated Wasm and ZIP are build outputs.

For a source build with embedded lanes, run `python tools/mojave.py "/path/to/Data/FalloutNV.esm" --package`. Omitting both package options creates just the JSON and binary. The default build never picks up a previous bake implicitly.

For an optional integration test of the compiled component, run the following in a Python virtual environment from this directory.

```sh
python -m pip install wasmtime==51.0.0
python tests/guest.py --quiet
python tests/guest.py --quiet --split
python tests/guest.py --pool
python tests/guest.py --pool --split
python tests/guest.py --market
python tests/guest.py --market --split
```

The first run tests the standalone core. The second runs all three Wasm components in separate stores with synthetic NVForever imports and checks ownership, patrol handoff, interrupted calls and fallback. The rejected setup messages are intentional. The market tests exercise retained panel events with real Wasm exports, mixed offers, cap conservation, stale stock, rollback, exact merchant identity, quota fallback, close/death/reload and settings. The pool tests additionally check settings, quota exhaustion, independent merchants, live-cap draining, delayed replacement, repeated native goals, outdoor loitering and same-actor departure. The quiet tests assert zero registered proxies, a natural handoff at 8,200 units, four-member combat and cargo accounting, and patrol kit allocation. To run the older WorldSim/alias/quest/survey regression suite, compile all packages with `cargo build --workspace --release --target wasm32-wasip2 --features debug-proxies`, copy the three resulting components into the corresponding mod.wasm paths in a temporary test directory, then run the guest harness there without `--quiet`. That feature deliberately reproduces legacy proxy rendering and two-member groups; never distribute those components. It exercises the actual Wasm exports and console functions, but cannot check visuals, engine scheduling or real save files.

## Baseline

From a fresh simulation at day zero, the deterministic seven-day run gives these cumulative counts. Cargo is measured in abstract units. Repelled counts patrol interventions.

| Day | Delivered | Stolen | Repelled |
| ---: | ---: | ---: | ---: |
| 1 | 232 | 41 | 22 |
| 7 | 1326 | 232 | 157 |

The day-seven simulation snapshot also stores replacement and live hub-dwell timers. Each completed survey adds a separate save key of up to 18,432 bytes. The test suite also checks a full year of daily save round trips. In-game runs starting at a different point in the hourly supply cycle can diverge.

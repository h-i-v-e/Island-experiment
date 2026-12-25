# Founding an island colony in TerraNullius

**Planting the flag dispatches the merchant brig. The civilian reaching it establishes the colony.** The village takes shape in the background while play continues. Nobody has to leave the island for it to appear.

## What the captain sees

1. Land by rowboat and collect fresh water. The game remembers the beach and the exact water source. A new **Plant colony flag** action shows a ghost flag, the 50 m boundary and the reason a spot is unsuitable.

2. Choose a reachable patch of dry ground. A short confirmation shows the home port, approximate sailing time and whether cavemen still threaten the landing. Confirming plants the flag and immediately dispatches the brig.

3. Follow the brig on the chart. If you stay on the island, watch it anchor off the original beach. Two boats bring three marines and a civilian ashore. The marines escort the civilian inland while the oarsmen row back to the brig.

4. When the civilian reaches the flag alive, the chart marks the colony immediately. A short notice warns anyone in the building plots before the village appears. The captain can watch from the common. The ship stays at anchor, the boats stay on the beach and the crew keep their orders. If the civilian dies first, the flag comes down and the chart shows when another expedition can sail.

## 1. Put the Palace and Government House in the capital

Use the existing Building Studio presets. The three-storey Palladian palace has a 38 × 24 m main block. The two-storey Palladian civic hall has a 28 × 18 m main block and suits Government House. Export both as editable recipes, add them to `TownRecipeCatalogue.asset` and the packaged capital fallback, and leave `VillageRecipeCatalogue.asset` unchanged.

Request one of each. Reserve prominent frontage near the main square alongside the cathedral. Include porticos, stairs and a clear walk to the road in the reserved area. The street planner currently starts with the largest footprints, so setting the Centre option alone cannot guarantee a good frontage. Try other orientations and nearby blocks before reducing optional housing. A tight site should produce a useful placement diagnostic and keep its harbour usable.

## 2. Capture the beach and water source

Use the dry, walkable point accepted by `ShoreExpedition.CheckLanding`. Save the seaward approach as well. Copy these into island-local coordinates before the boats move, exchange positions or return to the ship. If the captain swims ashore without a recorded landing, offer to mark an accessible stretch of beach first.

In `IslandResourceDiscovery.TryCollect`, remember the water marker position when the pickup succeeds. Measure the horizontal distance from the flag base to that point, including exactly 50 m. Each collected water source qualifies independently. Keep discovery separate from cargo quantities and the 24-hour morale reward, so a failed expedition can be retried without collecting a second ration or earning a second bonus.

**Recommended first release** — allow one active claim or established colony per ordinary island. Keep discovered water sources available for retries. A second flag on the same island should point the captain to the existing expedition. Other islands can receive expeditions when another brig is ready.

## 3. Check the site before anyone sails

Use a cheap local check while the flag moves. Reject water, cliffs, cave entrances, occupied plots and disconnected ground. Show a short instruction such as “Move 6 m closer to fresh water” or “Choose ground reachable from your beach.”

When the player settles on a spot, run one background survey against the actual village catalogue. Check that the beach connects to the flag, that a suitable anchorage lies offshore, and that the required buildings and paths fit. Reserve a small common around the flag. Rotate the streets or shift individual lots to suit the ground. Keep the flag and the water source accessible.

Save the successful layout seed, orientation, building footprints and paths with the claim. Keep the common and a connected strip beside the plots clear for anyone displaced by construction. Verify there is safe standing room for the supported population. Exclude the shoreline, seabed, landing, water source and caves from grading. Cancel stale surveys when the preview moves. Avoid a full village bake each frame. Confirm only after the site and a ready brig have both been reserved, so planting the flag always starts a voyage.

## 4. Dispatch the harbour’s own brig

The existing `PierAnchoredBrigs` system places a merchant brig at anchor outside each harbour. `AiShipTraffic` already accepts a specific ship prefab, sails it physically near the player and advances the voyage virtually at a distance. The missing link is a persistent identity shared between those systems.

- Give every harbour a stable record keyed by world, canonical coastal tile and pier ID. Remember its anchorage after the tile unloads. Use the captain’s departure port by default. If its brig is busy with another island, offer a ready brig from another known port for a new claim. Keep the present anchorage outside the sea walls as the home station so the Explorer’s berth stays clear.

- Reserve the brig and start an `AiShipVoyage` in the same operation. Transfer control of the visible hull, raise anchor and set sail if the port is loaded. Otherwise start the voyage virtually at its saved station. Suppress the harbour’s idle spawn until the same brig returns.

- Pick a deep-water position off the recorded landing, allowing for the Explorer, the brig’s turning circle, its anchor and the route for both boats. Follow a broad sea route around intervening islands. Use the current wind, tacking, draft and obstacle checks for the final approach. Replan a blocked leg and report delays on the chart.

- Keep distant voyages cheap. Use lightweight world and coastline data between active tiles. Avoid loading full islands to move a ship. Promote the existing voyage to a physical hull as it comes into view and retain it while boats are alongside.

## 5. Land four passengers and bring the boats home

| Boat | Passengers who go ashore | Crew who stay aboard |
| --- | --- | --- |
| First | Two marines to secure the landing | Two oarsmen |
| Second | The civilian and the third marine | Two oarsmen |

Give the brig its own manifest and boats. The captain’s roster, morale, cargo and selected shore party stay untouched. Reuse the existing passenger seats, rowing, beach survey, disembarkation and refloating work. Extract the parts of `RowboatEscort` that currently expect a player-led boat so both boats can steer to a saved point.

Aim for the player’s beach and use adjacent spots on the same connected shoreline. If space is tight, land the marines first and back the empty boat away before the civilian comes in. Never shift the player’s boat to make space. In unsafe surf, wait offshore and retry. Keep normal flooding and drowning rules once launched.

After unloading, each boat returns immediately to its assigned side of the brig. Once both boats are recovered or accounted for, the brig heads home even if the civilian is still walking. A failed colony has the same return journey. Start restocking on arrival at the home station. **One in-game day** is a suggested initial delay, exposed as a setting. Show the next available departure time. If the brig sinks before unloading, fail the attempt. If it sinks after unloading, let the escort continue. In either case, schedule a replacement at home after a longer delay so future claims remain possible.

## 6. Give the civilian a real escort

Send the civilian along the island navigation route to the flag. Put one marine ahead, one alongside and one behind. Marines use their existing musket and rapier combat and return to the civilian after a short pursuit. Pause the civilian under immediate threat, then regroup and continue. A blocked path triggers a new route to the same flag.

Cavemen currently recognise the captain and followers linked to the captain. Register the landing party as independent targets. Cavemen can pursue the unarmed civilian, while only combat-capable marines count in the odds calculation. Keep the existing personalities and cave alarm rules. The captain can defend the group without joining its formation.

**The civilian decides the result.** A marine casualty weakens the escort. A dead civilian ends the attempt immediately, including death on the crossing. Check death before accepting arrival in the same simulation step. Once a living civilian reaches the flag, record success exactly once. Surviving marines guard the site through construction. On failure, have survivors withdraw to the beach and retire from simulation once out of sight.

## 7. Resolve arrivals consistently when the captain sails away

These rules resolve an **undecided expedition** in single-player. Use the captain’s actual world tile, including the sea within that tile. A neighbouring island can remain loaded in the background. Once founded, every colony follows section 8 regardless of who stays, leaves or arrives.

| Situation | Result |
| --- | --- |
| Captain leaves while the brig is sailing | Continue the voyage. The captain can return before it arrives. |
| Captain is on the island tile when the brig anchors | Play the landing and escort. The civilian can survive even with cavemen present. |
| Captain is away at arrival and the island has no caveman sites, or has been cleared | Establish the colony, omit the boats and NPCs, and send the brig home. |
| Captain is away at arrival and the island still has cavemen | Fail the claim, explain why on the chart, and send the brig home. |
| Captain leaves during the landing or escort | Apply the same off-tile rule once, provided the civilian is still alive and the outcome is undecided. Preserve any return voyage already underway. |
| Captain leaves after the civilian reached the flag | Keep the colony permanently. |

Record whether the island has viable caveman sites when surveying it. Check the latest world-specific clearance record at the moment of resolution. An empty scene between 30-second spawn checks does not mean an island is clear. An island with no viable sites is safe even though it has no extermination record. If the survey is incomplete, finish it before confirming the flag.

On failure, preserve the discovered water source and beach. Require a fresh flag once the assigned brig has returned and restocked. Show the reason and remaining wait at the site and on the chart. A player who clears the caves while the ship is on its way should benefit from that immediately.

## 8. Build the village while the island is occupied

**Founding is a world event.** Both success paths record the mission, canonical island, approved layout and new island revision in one durable operation. Reserve the plots immediately against competing claims and construction. Give this decision to the local simulation in single-player and the server in multiplayer. A player standing on a plot, crossing a tile boundary, disconnecting or withholding a loading acknowledgement cannot delay or reroll the village.

### Prepare a second copy

1. While the brig sails, use spare worker time to prepare the surveyed site. Keep the result private until success and discard it on failure. If it is missing at founding, queue it immediately. An unloaded island only needs its saved revision and prepared data. It needs no live Unity scene. Loading it must select the founded layout even if preparation is still running.

2. Extend `CoherentIslandFactory` and `IslandGenerationRequest` to capture the ordinary island’s village catalogue, dependencies and approved site. Reuse the Rust planner and prototypes with the common fixed at the flag. The pier planner can search 100–200 m away. This village needs no pier, capital or river mouth.

3. Start from a separate handle to the original terrain snapshot with the same seed and transform. Grade lots and paths once, clear vegetation and connect a footpath to the landing before exporting surfaces, collision and navigation. Key prepared terrain, atlases, horizon, chart and navigation by base identity, site, layout, dependencies and revision. Keep the base snapshot reusable. Reject stale results, including late horizon callbacks, for every wrapped copy.

4. For a resident island, give `IslandWorldManager` a pending replacement beside its live entry. Calling `IslandGenerator.GenerateAsync` on the live generator clears its current runtime. Run `IslandGenerationWorker` on the new request instead. Split `IslandRuntimeInstaller` before activation so Unity can upload in small main-thread slices under an inactive root. Keep the original island focused, playable and responsible for all queries throughout. Avoid the arrival loading pause.

5. Prepare collision across the changed area and under every actor and hull, including those away from the camera. Update `TerrainAreaPin` footprints as they move. Keep the whole change area ready so walking between plots cannot restart preparation. Build navigation early and isolate temporary NavMesh seam probes from the live mesh. Defer public registration of pins, navigation, ocean masks and gameplay callbacks until the handover. Limit replacement work to one extra detailed island at a time and measure peak memory.

### Switch islands without respawning anyone

Choose the switch tick once the simulation has the replacement ready. Warn people in affected plots and give them a short, fixed time to step clear. Keep live actors, vessels and loose gameplay objects outside the disposable island root. At the switch, read their **latest** poses and supports, including anyone who arrived during preparation. A sailor who walked 30 m while the village was being built keeps that progress.

| Situation at the switch | What changes |
| --- | --- |
| Standing on unchanged ground or in a cave | Keep position and facing. Rebind the ground contact on the same surface, including the correct cave level. |
| Ground raised or lowered | Keep island-local X/Z and heading. Adjust only foot height to the new walkable surface and refresh the controller’s support without triggering a fall. |
| Inside a new wall, foundation or obstruction | Find the nearest clear, reachable outdoor spot on the same side of barriers. Check the whole capsule against the new geometry and other actors. Reserve distinct spots in stable actor-ID order, using the surveyed clear strip or common as a fallback. Keep the layout fixed even if every plot is occupied. |
| Swimming, jumping or falling | Preserve position, velocity and movement state unless the new geometry intersects the body. Keep existing fall and drowning consequences. |
| Sailing, anchored, beached, boarding or seated | Leave hulls, anchors, joints, velocities, flooding and passengers intact. Preserve deck, seat and boarding transforms relative to the vessel. Never snap passengers to the seabed or restart a voyage. |

Validate recovery positions against the prepared collision data before retiring any support. In one main-thread operation with no intervening physics step, withdraw the old registrations, switch the manager entry, focus and horizon, activate the new terrain and town, synchronise physics and rebind contacts. Hold gameplay notifications until the switch succeeds.

Refresh `PlayerController` ground contacts, crew routes, cave and navigation references, resource markers and cached terrain contacts. Keep actor identities, health, inventories, orders and combat state. `CavemanEncounterDirector` must rebind the current encounter on the same tile without ending the visit. Preserve casualties, discovery rewards, removed resources and the flag. Protect the common from new spawns without clearing the island.

Release the old runtime only after the handover succeeds. On failure restore its registrations and actor contacts, retain the founded record and retry the same revision. An unload can release Unity objects but cannot cancel the world change. A return visit must use the same name and layout.

### Multiplayer handover

The server sends the approved layout and revision early, then announces the switch tick. It controls collision, interaction and any position corrections. Check actions against the active server geometry even while a client displays the old island. A slow client catches up from the server’s current state. Never wait for all clients to acknowledge. Late joiners receive the active revision and any scheduled change. Apply corrections once per actor and revision.

Before enabling multiplayer, move the expedition outcome in section 7 to the server too. Keep an active landing progressing when the captain disconnects. Watching it, leaving the tile or changing camera must never select an easier outcome for the group.

## 9. Save the voyage and the colony separately

Keep a small world record beside the existing cleared-islands save. Identify the world by scene, seed and sea name. Use the wrapped east–west tile ID and island-local positions for the water, landing, approach and flag. Save the mission ID, crew outcomes, current route leg, voyage progress and remaining restock time. Keep Unity object references out of the save.

| Record | Progression |
| --- | --- |
| Colony attempt | Flag planted → brig approaching → landing → escort → founded or failed |
| Merchant brig | Ready → outbound → anchored → collecting boats → homeward → restocking → ready |

Write both records together at each transition. Save the founded revision and approved layout independently of temporary meshes and cache files. On restart, reconcile the saved world and actor revisions before resuming movement. Finish any outstanding replacement without replaying the landing, rewards or a completed position correction. Ignore duplicate arrival and death callbacks. If a route or terrain job fails technically, retry that job and retain the claim. Only gameplay outcomes should cost the player an expedition.

## Build order and acceptance checks

1. **Capital buildings.** Verify one Palace and one Government House across several capitals, including a cramped harbour. Walk the entrances, check distant models and confirm ordinary villages still use their own catalogue.

2. **Survey and village.** Exercise the full path with an immediate test arrival on a safe island. Accept 49.9 m and 50 m and reject 50.1 m. Test an inaccessible hillside, a narrow beach, a failed survey and a return visit. Confirm the flag survives, the village appears once and old cached terrain cannot hide it.

3. **Occupied island.** Use the test arrival before integrating the brig. Keep the captain ashore throughout, move a crew member between plots during the build, leave one aboard the anchored ship and a boat on the beach. Check that the same actors continue from their positions at the switch. Repeat in a cave, mid-jump, mid-boarding and with two actors inside a future wall. Check for lost ground contact, duplicate colliders, unwanted damage, repeated rewards or a changed anchor point.

4. **Interruption and recovery.** Fail preparation and activation separately. Unload during preparation, save before and after the switch, and deliver an older result last. Verify the old island stays playable on failure, the same village recovers once, and native handles, pins and navigation registrations return to normal.

5. **Merchant traffic.** Replace the test arrival with the real brig. Watch departure, approach and return from both ends. Cross the world seam and reload midway. Verify one hull, one claim and one restock timer, with no extra islands loaded to simulate travel.

6. **Landing and combat.** Test a beach occupied by the player’s boats, a single landing slot, rough surf, a marine casualty, the civilian’s death and a successful defence. Verify the rowers return, the brig can leave during the escort and the captain’s roster is unchanged.

7. **Absence and retry.** Repeat the outcomes table with active caves, cleared caves and no caves. Leave and return before arrival, depart mid-escort and save during restock. Confirm each failure permits exactly one fresh dispatch when ready.

8. **Multiplayer.** Have one player camp on a plot while another stays offshore. Withhold readiness, reconnect across the world seam and send an interaction through a new wall. Compare with an empty island. Require one founding event, the same layout and no client veto, duplicate occupants or interaction through the wall.

9. **Performance and feedback.** Measure preparation time, peak memory and the longest frame during the switch with a cold and warm cache. Check that the arrival splash stays hidden on a live island. Verify the chart shows progress, sailing time, risks and the reason for any delay or failure.

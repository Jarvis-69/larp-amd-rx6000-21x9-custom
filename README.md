# larp-amd · RX 6000 · 21:9 · custom

> larp-amd tuned for a Radeon RX 6000 and a 21:9 ultrawide screen: pull requests ahead of upstream, a few patches of its own, and settings files ready to copy.

This repository is a personal fork of [larp-amd](https://github.com/iceboerg00/larp-amd), the AMD variant of the [larp](https://github.com/larpcity/larp) compatibility layer. It starts from larp-amd 4.6.1 and adds pull requests that are not merged yet, plus a few patches of its own. It also holds the settings files in use, at the same paths as in the game folder.

It comes in two versions: the **stable** one, already played, in the [`stable`](https://github.com/Jarvis-69/larp-amd-rx6000-21x9-custom/tree/stable) branch, and the **test** one, with new things to try, in the `main` branch described here. A **PortWatch** build, in the [`portwatch`](https://github.com/Jarvis-69/larp-amd-rx6000-21x9-custom/tree/portwatch) branch, is the stable code with the settings of the PortWatch Lab's test method. See [Versions](#versions).

Everything is tuned and measured on a single machine:

| Part | Model |
|---|---|
| Graphics card | Radeon RX 6900 XT (RDNA 2, 16 GB), Adrenalin 26.11.2 driver |
| Processor | Ryzen 9 5900X, 32 GB of memory |
| Screen | 3440x1440 (21:9) |

This is not an official release. If you report a problem to larp-amd or LarpCity, say that you use this version.

**This repository contains no file, code or asset of the game.** You provide your own, as with larp-amd.

## What it gives

The measurements come from the `logs\play.log` files of real sessions. The settings changed a little from one row to the next. To compare different scenes, the FPS are normalised to the same load of 7,000 objects drawn per frame. These are the FPS the card renders, before frame generation.

| Version | FPS at equal load | Median FPS of the session |
|---|---|---|
| larp-amd 4.6.1 | 25.2 | 25.2 |
| + PRs #832 to #835, #661, #720, #873 and #444 | 29.3 to 29.8 | 28.4 to 29.6 |
| + render scale 0.54 | 31.4 to 31.9 | 31.7 to 33.5 |
| Test 1: + #134, #911, effects and sun shadows at the console's values, balanced render (0.58) | 29.6 | 27.9 |
| Test 2: + object detail distance 1.5 | not measured on its own | not measured on its own |
| Test 3: + LarpCity's submission, streaming and shadow fixes, depth of field, vignette and film grain off | 26.5 | 24.6 |
| Stable 2: + larp.exe DPI aware (measured before the textures-at-speed patch) | 30.9 | 30.6 |

The test 3 session was spent in a very dense city (11,000 objects drawn per frame in median), the stable 2 one in more varied places (7,000 in median): the gap between them is not only the DPI fix. Since test 2, the object detail distance of 1.5 draws more detailed objects further away, and its cost is not separated from the rest. Test 5 puts it back to the console's 1.

With XeSS 2x frame generation, this gives about 63 FPS shown (median) with the 0.54 render scale, about 54 with the balanced render, about 48 in the dense city of the test 3 session and about 61 in the stable 2 session, against about 50 with larp-amd 4.6.1.

In a very dense city (11,000 to 12,600 objects per frame), the base drops to about 20 to 22 FPS: that is the card's limit.

Tests 6 to 25 were measured with the settings in use on this machine, not the ones supplied until stable 4 (most effects low, ray-traced shadows on, render scale 0.7 to 0.9, then from test 12 the console's quality scale, 0.67, with the console's sun, local and soft shadows, in test 16 more effects at the console's values, from test 17 the console's trees, then water quality, from test 20 ten more effects at the console's values, and from test 21 three more and a render scale of 0.75), so they are not in the table. Since stable 5, the supplied files are those settings. Step by step:

- test 6: about +3%, and steadier (no more half-second hitches);
- test 7: +7% in a dense city (9,000 to 10,000 objects per frame), at a slightly higher render scale: the card no longer waits for the processor;
- test 8: no visible change;
- test 9: +4 to +6% in medium and dense scenes, 53.6 FPS shown in median against 49.7;
- test 10: no measurable change (+1 to +3% depending on the load, within the spread between scenes);
- test 11: no measurable change in FPS, but far fewer hitches;
- test 12: no measurable change;
- test 13: 31.5 FPS in median over 16 minutes (32.4 at equal load), 62.7 shown;
- test 14: 29.7 FPS in median over 18 minutes in denser places (9,000 objects per frame), 31.2 at equal load, 59.5 shown;
- test 15: FSR frame generation tried again, with the fixes below: its rhythm measured as steady as XeSS's, but its pictures looked choppier at about 29 rendered FPS, so XeSS 2x stays;
- test 16, stable 5, with the supplied files: 29.9 FPS in median over 18 minutes (7,000 objects per frame), 29.6 at equal load, 60.0 shown, no error in the log, and only two short hitches after the loading. With the fast multiply on and still unguarded (`fast_legacy_mul`, see below): 34.0 at equal load;
- test 17, the fast multiply with its guard: 31.6 FPS in median over 44 minutes (7,200 objects per frame), 31.7 at equal load, 62.0 shown, no error in the log. The scenes differ, so how much of the unguarded gain the guard keeps is not measured apart;
- test 18: not played on its own;
- test 19, stable 6: 33.4 FPS in median over 17 minutes (6,700 objects per frame), 32.9 at equal load, 66.6 shown, no error in the log, and no pause over a tenth of a second after the first two minutes;
- test 20: 33.1 FPS in median over 29 minutes, 32.9 at equal load, 65.5 shown: the same as test 19, with ten more effects at the console's values;
- test 21, with the 0.75 render scale (27% more pixels): 31.2 FPS in median over 28 minutes, 31.7 at equal load, 62 shown;
- tests 22 and 23: the game's async compute on a real compute queue of the card. Test 22 crashed while loading, test 23 froze after 33 seconds in the city: taken out again;
- test 24: 30.5 FPS on average over 7 minutes in the city (9,200 objects per frame), 32.1 at equal load, 60.4 shown;
- test 25, stable 7: 31.3 FPS on average over 6 minutes, in places as dense (9,300 objects per frame), 32.3 at equal load, 62.3 shown, no error in the log.

From test 21's second session on, every frame is counted, where the older figures come from one second out of five. Counted that way, for the dense city, where the processor is the limit:

| Version | At 10,000 objects per frame, processor-limited | Over 11,000 objects per frame |
|---|---|---|
| Test 21 | 27.0 | 26.0 |
| Test 24 | 29.6 | 28.1 |
| Test 25, stable 7 | 30.8 | 30.3 |

Two free-play sessions of the same version can differ by 1 to 2 FPS, and those of tests 24 and 25 are short: take the trend, not the decimals.

## What changes in the engine

larp-amd pull requests included, not yet merged into 4.6.1:

| PR | What it brings | Author |
|---|---|---|
| [#832](https://github.com/iceboerg00/larp-amd/pull/832) | Fewer waits between the card's queues, geometry sent in one block | oopsmishap |
| [#833](https://github.com/iceboerg00/larp-amd/pull/833) | Faster translated shaders (includes [#731](https://github.com/iceboerg00/larp-amd/pull/731) by TibixDev) | oopsmishap, TibixDev, SteamEngineAmur |
| [#834](https://github.com/iceboerg00/larp-amd/pull/834) | Residency priorities in the card's memory | oopsmishap |
| [#835](https://github.com/iceboerg00/larp-amd/pull/835) | CPU optimisations taken from LarpCity | oopsmishap |
| [#661](https://github.com/iceboerg00/larp-amd/pull/661) | Native ultrawide output and HUD placement | addi1000 |
| [#720](https://github.com/iceboerg00/larp-amd/pull/720) | No more blue outlines on water at night | TibixDev |
| [#873](https://github.com/iceboerg00/larp-amd/pull/873) | Capped ray tracing loops and guards against card hangs | shadow9owo |
| [#444](https://github.com/iceboerg00/larp-amd/pull/444) | No more stale textures after a renderer reset | TibixDev |
| [#134](https://github.com/iceboerg00/larp-amd/pull/134) | The game's archives are read in parallel, so HD quality arrives sooner | SleepyYui |
| [#911](https://github.com/iceboerg00/larp-amd/pull/911) | Loops of the translated shaders exit cleanly at their limit: fewer wasted registers on AMD, so faster shaders, above all the shadow one (gain measured on an RX 6700 XT) | mahhnameisjeff |
| [#997](https://github.com/iceboerg00/larp-amd/pull/997) | larp's frame generation pacing keeps an even rhythm when the game's frame times vary. With FSR frame generation only, not XeSS (since test 15) | PregantHIppo |
| [#1022](https://github.com/iceboerg00/larp-amd/pull/1022) | The buffers of larp's copies to the card are kept in a pool and used again, instead of being made and freed for each copy: fewer hitches when objects leave and re-enter the view, as when zooming with a scope (`exp_copy_pool`, since test 16) | TheDragonClaw-dev |
| [#1056](https://github.com/iceboerg00/larp-amd/pull/1056) | HDR10 output: the HDR scene becomes the base of the picture and the interface goes over it, and the brightness of the F9 and F10 panels is right. Nothing changes with `hdr = off`, the default (since test 24) | Alan |

[LarpCity](https://github.com/larpcity/larp) pull requests ported into larp-amd's code, some of them through [oopsmishap's larp-amd branch](https://github.com/oopsmishap/larp-amd). #1396, #5514 to #5519, #5294, #3458, #2998, #3260, #3261, #3535, #5508, #5918, #4916, #5980, #5970, #5949, #5974, #3832 and #5517 change the shader translator, so shaders are rebuilt once at the first launch:

| PR | What it brings | Author |
|---|---|---|
| [#3900](https://github.com/larpcity/larp/pull/3900) | Only the changed parts of buffers are sent to the card again: far fewer copies | molodayamama |
| [#2253](https://github.com/larpcity/larp/pull/2253) | Copies to the card start before texture work, and readbacks after it | Kisanae |
| [#3570](https://github.com/larpcity/larp/pull/3570) | Consecutive submissions to the card are coalesced: fewer submissions per frame | topangag |
| [#4448](https://github.com/larpcity/larp/pull/4448), [#4969](https://github.com/larpcity/larp/pull/4969) | Texture mip levels are read outside the lock, and faster: fewer hitches when textures arrive | owsware |
| [#3092](https://github.com/larpcity/larp/pull/3092) | The textures of mip levels are made ahead, on a thread of their own | muffincobra |
| [#4258](https://github.com/larpcity/larp/pull/4258) | Textures are detiled in the background on 1 to 4 threads: HD quality arrives sooner | RodriMora |
| [#4014](https://github.com/larpcity/larp/pull/4014) | Urgent DirectStorage reads keep their priority | vanya890 |
| [#710](https://github.com/larpcity/larp/pull/710) | No more dark squares in the sun's shadows | XG2020 |
| [#3958](https://github.com/larpcity/larp/pull/3958) | Fixed denoising of ray-traced local light shadows (useful from `rt_local_shadows = medium` up) | Hoernchen |
| [#4784](https://github.com/larpcity/larp/pull/4784) | F10 switch for the depth of field | OrangeCrane1738 |
| [#3953](https://github.com/larpcity/larp/pull/3953) | F10 switches for the vignette, film grain and lens flares | DrinkYourKoolAid, gamingwithhomie |
| [#3108](https://github.com/larpcity/larp/pull/3108) | Cutscenes on a screen wider than 16:9: the interface's black strips are left out, so the picture keeps its own bars across the whole width, without a second, deeper pair in the middle 16:9 (since test 5) | BigChenga1 |
| [#3863](https://github.com/larpcity/larp/pull/3863) | The game's command lists are translated by threads of larp (`defer_lists`); the game then keeps 5 recording threads and its async compute stays off. In a dense city, the card no longer waits for the processor (since test 6) | JonasGMorsch |
| [#3326](https://github.com/larpcity/larp/pull/3326) | Large late submissions are split into closed groups: the processor prepares while the card runs (since test 6) | larping-clanker |
| [#3569](https://github.com/larpcity/larp/pull/3569), [#1485](https://github.com/larpcity/larp/pull/1485) | Targeted per-resource barriers instead of global ones, redundant barriers removed (since test 6) | topangag, eyyun |
| [#1230](https://github.com/larpcity/larp/pull/1230), [#1229](https://github.com/larpcity/larp/pull/1229), [#1448](https://github.com/larpcity/larp/pull/1448), [#2167](https://github.com/larpcity/larp/pull/2167), [#1717](https://github.com/larpcity/larp/pull/1717), [#1881](https://github.com/larpcity/larp/pull/1881) | oopsmishap's "Track A" bundle: untouched empty command lists are not sent, faster recording paths, a faster present, sorted table cursors for ray tracing, small copies in shared heaps, AVX2 BCPack decompression (since test 7) | Logan1h, talfour, ExzoTikStyle, vanya890, eipastel, scratchyone |
| [#2581](https://github.com/larpcity/larp/pull/2581) | larp's helper lists are joined to the game's submission: fewer submissions per frame (`coalesce_sends`, since test 7) | razinhs |
| [#2416](https://github.com/larpcity/larp/pull/2416) | No more per-draw COM casts, fewer locks on binds and submissions (since test 7) | molodayamama |
| [#4241](https://github.com/larpcity/larp/pull/4241), [#2112](https://github.com/larpcity/larp/pull/2112) | Texture transitions and constant pre-copy barriers batched per list (since test 7) | sagita88123, scratchyone |
| [#1444](https://github.com/larpcity/larp/pull/1444), [#4230](https://github.com/larpcity/larp/pull/4230) | Ray tracing: live BLAS table in the card's memory, coalesced barriers, batched map locks, structure checks cached per list (since test 7) | eyyun, sagita88123 |
| [#3765](https://github.com/larpcity/larp/pull/3765) | The ray-traced shadow shader skips procedural primitives and loads its data in vectors (since test 7) | ZerefDragnee1l |
| [#1396](https://github.com/larpcity/larp/pull/1396) | Fewer instructions around raw and constant loads in the translated shaders (translator, since test 8) | xstraok |
| [#5499](https://github.com/larpcity/larp/pull/5499) | Streamed geometry kept whole in the card's memory on cards of 14 GiB or more: no more copy-queue waits for its tile mappings (since test 8) | vezlin1 |
| [#5401](https://github.com/larpcity/larp/pull/5401) | AMD root signatures: constants first, unused stages denied (since test 8) | snakeed |
| [#4487](https://github.com/larpcity/larp/pull/4487) | XeSS frame generation runs on a compute queue of its own: the card no longer idles while it makes the generated frame (`xefg_queue`, since test 9) | JonasGMorsch |
| [#5516](https://github.com/larpcity/larp/pull/5516), [#5514](https://github.com/larpcity/larp/pull/5514), [#5518](https://github.com/larpcity/larp/pull/5518), [#5519](https://github.com/larpcity/larp/pull/5519) | Translator: native bitfield extracts, the console's division sequences folded into one division, a modulo moved out of the memory accesses' hot path, faster float class tests and 24-bit multiplies. Exact, so the picture does not change (since test 10) | vezlin1 |
| [#5502](https://github.com/larpcity/larp/pull/5502) | Render targets and depth buffers that the shaders then read keep their compression: the card no longer decompresses them at each such use (`keep_compression`, since test 11) | vezlin1 |
| [#5501](https://github.com/larpcity/larp/pull/5501) | The twins of depth textures are ordered by barriers on them alone, instead of global barriers that drain the whole card (`scoped_twin_barriers`, since test 11) | vezlin1 |
| [#5294](https://github.com/larpcity/larp/pull/5294), in part | Translator: fewer address and bound instructions around raw and constant loads on waves of 64 (since test 11) | xstraok |
| [#3458](https://github.com/larpcity/larp/pull/3458) | Translator: table constant views read at fixed places go through root views of their own, in one step instead of a chain of several (`direct_constants`, since test 12). Since test 14, with the fix posted in its review: those views read no further than the old way did | egemego, AritoUser |
| [#5498](https://github.com/larpcity/larp/pull/5498) | The ray tracing structures of the static world are built for faster rays (`rt_fast_trace`, since test 12) | vezlin1 |
| [#5497](https://github.com/larpcity/larp/pull/5497) | Two of larp's read-only root views marked static, so the driver can cache their loads (since test 12) | vezlin1 |
| [#5573](https://github.com/larpcity/larp/pull/5573), [#5646](https://github.com/larpcity/larp/pull/5646) | Processor side: command allocators go back to the thread that used them; no lock and no allocation in a submission where no copy in the card's memory changed (since test 12) | brutalizer69, modeape |
| [#5576](https://github.com/larpcity/larp/pull/5576) | A depth twin's copy clamped to its texture's mips and slices, where it copied nothing before (since test 12) | al-elessar |
| [#5243](https://github.com/larpcity/larp/pull/5243) | A barrier after the game's cull of distant lit windows, against the lights of closed interiors flickering at night on AMD ([#3622](https://github.com/larpcity/larp/issues/3622); `window_cull_order`, since test 13) | FixItFoundry |
| [#3968](https://github.com/larpcity/larp/pull/3968), [#3969](https://github.com/larpcity/larp/pull/3969), [#4130](https://github.com/larpcity/larp/pull/4130) | FSR 3.1 frame generation: AMD's passes swapped for ones built from FidelityFX SDK v2.4.0, against smears at the screen edges, behind the player's car and on its shadow. With FSR frame generation only, not XeSS (since test 15) | c0ldpiston, P2xe1 |
| [#2998](https://github.com/larpcity/larp/pull/2998) | Translator: the fog's tile worklists bounded to the visible reconstruction grid, against rectangles in the sky when the camera turns (since test 17) | geektechniquestudios |
| [#3260](https://github.com/larpcity/larp/pull/3260), [#3261](https://github.com/larpcity/larp/pull/3261) | Translator: compact pixel exports go through the native colour mask, and the decoration blur's table reads get a bounded view, so the mirror makeup no longer turns the face brown and glossy ([#3259](https://github.com/larpcity/larp/issues/3259); since test 17) | iPixzl |
| [#3785](https://github.com/larpcity/larp/pull/3785) | A replacement shader for the water tile generator, with explicit barriers and integer views: water reflection tiles are no longer dropped under waves of 64 on AMD (since test 18) | 1vxw |
| [#3535](https://github.com/larpcity/larp/pull/3535) | Translator: the five pixel shaders that larp-amd translates with lanes leaving at the kill run every lane on to the export instead, so the lanes beside a killed one keep their quad partners: no stepped outlines on cut-out edges such as foliage (`kills_go_on`, since test 19) | bobjoe400 |
| [#5508](https://github.com/larpcity/larp/pull/5508) | Translator: on AMD, compute shaders whose lanes are independent declare waves of 32 instead of leaving the wave size to the driver (`amd_wave32_cs`, since test 19) | vezlin1 |
| [#5918](https://github.com/larpcity/larp/pull/5918), [#4916](https://github.com/larpcity/larp/pull/4916) | Translator: constants written inside 64-bit and 16-bit instructions are read as the console reads them (since test 20) | s3lverd, Yahiake |
| [#5980](https://github.com/larpcity/larp/pull/5980), [#5970](https://github.com/larpcity/larp/pull/5970) | Translator: no widening of branches around a group barrier that some waves would not reach, and buffer strides found through descriptors that depend on a branch or a loop (since test 20) | ExzoTikStyle |
| [#5949](https://github.com/larpcity/larp/pull/5949), [#5974](https://github.com/larpcity/larp/pull/5974) | Translator, opt-in: descriptors made once above the branches and loops that use them (`opt_hoist`), conditions simplified with what the branches around them say (`opt_guarded`); both on here (since test 20) | ExzoTikStyle |
| [#5323](https://github.com/larpcity/larp/pull/5323) | The fourth corner of a rectangle rounded as the card does (since test 20) | Avttok |
| [#4406](https://github.com/larpcity/larp/pull/4406) | The log gives the game's own value of every setting, which is the console's (since test 20) | jonathansigg |
| [#3832](https://github.com/larpcity/larp/pull/3832) | Translator: the finest level allowed is kept when a cube texture is read with explicit gradients (since test 21) | Fama Roman |
| [#5517](https://github.com/larpcity/larp/pull/5517) | Translator: no second read for a 16-bit value that cannot straddle two words (since test 21) | vezlin1 |
| [#1824](https://github.com/larpcity/larp/pull/1824), [#5132](https://github.com/larpcity/larp/pull/5132) | The echo of telephones, televisions and speakers is computed 2 to 3 times as fast (`dsp_fft`), and a broken sample no longer silences it for a while (since test 24) | ExzoTikStyle, liam-mcelhaney122 |
| [#4404](https://github.com/larpcity/larp/pull/4404), [#5399](https://github.com/larpcity/larp/pull/5399) | When thousands of textures arrive at once, their copies go out as one batch instead of one by one, against hitches (`mips_batch`, since test 25) | RodriMora, Baichuan |
| [#2839](https://github.com/larpcity/larp/pull/2839), [#4136](https://github.com/larpcity/larp/pull/4136), [#4910](https://github.com/larpcity/larp/pull/4910) | The once-a-frame update of the buffers that shaders pick by number no longer looks twice at the same one, leaves the unchanged ones alone, and no longer goes back over all of them when a lot of textures arrive (since test 25) | TreXito, haroldrc, s3lverd |

From oopsmishap's branch as well: the cascaded shadow replacement shader, rewritten (about 3 times faster on an RX 7900 XTX at 1440p, the same output bit for bit, since test 6), and procedural primitives skipped in the translated ray queries (since test 8).

From [Edynu's larp-amd-rdna](https://github.com/Edynu/larp-amd-rdna), since test 18: two exact clean-up passes over the translated shaders. Blocks that only jump on are left out of compute shaders (`JUMPS`), and the blocks a loop's branch enters from the side are copied into each predecessor (`TAILS`), so AMD's compiler needs fewer registers: by Edynu's measurements, a screen-probe shader goes from 256 registers with spills to 192 without, two lighting ones from 193 and 170 to 113 and 105, and the intro cutscene from 31.8 to 33.4 FPS on an RX 6900 XT. `LARP_SHADER_OPT=255` turns `TAILS` off, `127` both.

From Edynu as well, on the processor's side: each frame's lighting job is taken first by the threads that prepare the frame, and a full job queue makes the game wait for room instead of losing a job, which froze it (`lighting_first`, since test 21; Edynu measured 45 to 52 FPS in a corner of the city, on a Ryzen 9 5900X and an RX 6900 XT); the game's sound is decoded on a thread of its own (`apu_ahead`, since test 24); and the crash records no longer write a text for each object drawn (since test 24).

From missionaryj's lisan-al-gaib, since test 24: a lighter once-a-frame update of the buffers that shaders pick by number (45.6 to 46.9 FPS on an RX 7700 XT, by the author's measurements), and the idea of making the world's textures as soon as the game asks for them (`tex_ahead`).

From [skuza-oss's vodka](https://github.com/skuza-oss/vodka), since test 17: the guard of the fast multiply (`fast_legacy_mul`, below). Since test 20, two changes to the game's job threads, by MunchkinSlayer after LarpCeption: threads with work waiting are woken when the main thread waits for them (`join_wake`, [#512](https://github.com/skuza-oss/vodka/pull/512)), and they go to sleep and wake up without Windows events (`job_futex`, [#513](https://github.com/skuza-oss/vodka/pull/513)).

Own patch, in the code: **raised anisotropic filtering** (`LARP_ANISOTROPY`, the `anisotropy` key). Every anisotropic filter of the game uses at least the chosen number of samples, up to 16. This covers the filters of its descriptor tables and, since test 3, the ones declared in the code of its shaders: about 1,000 of 65,000 filters, mostly 4x. Other filters do not change. Since test 5, the supplied `options.ini` leaves it at `default`, the game's own filtering, so as not to go above the console. The idea of extending it to the shaders' filters comes from LarpCity (Jordan, `LARP_ANISO_16`).

Own patch, since stable 2: **DPI awareness**. larp.exe has no DPI manifest, so at a display scale other than 100% Windows scaled its window: the picture went through a scaled composition, a little softer, with a one-pixel bar at the right edge of a 3440x1440 screen at 125%. larp.exe now declares itself DPI aware when it starts, and the "Override high DPI scaling" compatibility option is no longer needed.

Own patch, since stable 2: **textures kept rising at speed** (`texture_speed_drop`, F10 Picture page). While the camera moves faster than a threshold, the game's texture streaming stops raising textures to finer levels and lowers the ones on their way up, so HD arrives only once you slow down. With `texture_speed_drop = off` the threshold is held far above any speed, so textures keep rising while driving or flying; `on` puts the game's value back, live. The streaming memory budget is not touched. The log gives the game's threshold and, every five minutes, how much of the time was spent over it. Since test 5, the supplied `settings.ini` keeps `on`, the console's behaviour.

Own patch, since test 7: **a null descriptor table** in place of a table handle outside the heap, against two device removals seen during the tests.

Own patch, since test 9: **bytes going up on the graphics queue** (`copies_on_graphics`). The game's buffers going up to the card are sent on the graphics queue, in the submission's batch, and no longer on the copy queue, which the card waited for: about 3% of each frame's time in test 8.

Own patch, since test 12: **larp's own shaders compiled at the highest optimization level** (the indirect argument clamp, the ray tracing structure helpers, the card compare and fetch, the planes, the sharpening), as LarpCity #5476 does for the ray tracing ones.

Own patch, since test 25: **the buffer update prepared ahead** (`heap_ahead`, after an idea of Edynu's). Once a frame, larp brings up to date the buffers that the game's shaders pick by number. It did so on one of the game's own threads, for about 13% of the time in a dense city, even after missionaryj's lighter version. A thread of larp's now prepares it all along the frame, and the game's thread only does the last changes, so nothing is seen a frame late: about 1% of the time.

Own patch, since test 24: **streamed textures made earlier** (`tex_ahead`). On top of #3092, the texture is made as soon as the game asks for the change, and up to 4,096 may be ready ahead instead of 256.

Patch taken from LarpCity: **object detail distance hold** (`lod_scale`). The game resets this distance to 1 when it starts; the patch puts the chosen value back. It does nothing when `lod_scale = default`. Since test 5, the supplied `settings.ini` leaves `lod_scale = default`, the console's value, so the hold does nothing.

Own keys added to the `bin/launch.ps1` launcher, set in `options.ini`:

| Key | Values | Effect |
|---|---|---|
| `upscaler_scale` | `default`, or 0.33 to 1 | Fine render scale, between the F10 menu's steps |
| `anisotropy` | `default`, 2, 4, 8 or 16 | Least number of samples used by the game's anisotropic filters: 16 puts them all at the maximum |
| `card_times` | `off` or `on` | Measures the card's time per part of the frame, in the log |
| `virtual_hud` | `off` or `on` | Virtual HUD of #661, experimental: the game itself lays out the whole HUD for the screen's width. `on` since test 5. No renderer reset at `screen edges` 100%; another placement or scale in F10 resets it about 30 s after the start |
| `defer_lists` | `off`, `on` or `auto` | The game's command lists translated by threads of larp (#3863). `on` here; `auto` tries both ways in game and keeps the faster; `off` as before test 6 |
| `coalesce_sends` | `on` or `off` | larp's helper lists joined to the game's submission (#2581). `off` is the way back |
| `skip_untouched_lists` | `on` or `off` | The game's untouched empty lists are not sent (#1230). `off` is the way back |
| `copies_on_graphics` | `on` or `off` | Bytes going up sent on the graphics queue (own patch). `off` is the way back |
| `xefg_queue` | `compute` or `graphics` | XeSS frame generation on a compute queue of its own (#4487). `graphics` is the way back |
| `keep_compression` | `on` or `off` | Textures that the shaders read kept compressed (#5502). `off` is the way back |
| `scoped_twin_barriers` | `on` or `off` | Barriers on the depth twins alone (#5501). `off` is the way back |
| `direct_constants` | `on` or `off` | Table constant views read through root views of their own (#3458). Part of the shader translation: a change rebuilds the shaders at the next start. `off` is the way back |
| `rt_fast_trace` | `on` or `off` | Static ray tracing structures built for faster rays (#5498). `off` is the way back |
| `window_cull_order` | `on` or `off` | A barrier after the cull of distant lit windows (#5243). `off` is the way back |
| `exp_copy_pool` | `on` or `off` | The buffers of larp's copies kept in a pool and used again (larp-amd #1022). At most 256 MB unused kept in the PC's memory and as much on the card. `off` is the way back |
| `fast_legacy_mul` | `off` or `on` | The console's multiply (0 times anything is 0) translated to a plain multiply wherever neither factor may be infinite or NaN (the idea of LarpCity #5136, with vodka's guard): shorter translated shaders. `on` here since stable 6; `off` is the console's behaviour, and the way back if black blocks appear. Part of the shader translation: a change translates the shaders again at the next start |
| `amd_wave32_cs` | `on` or `off` | On AMD, compute shaders whose lanes are independent declare waves of 32 (#5508). Part of the shader translation. `off` is the way back |
| `kills_go_on` | `on` or `off` | The pixel shaders larp-amd translates with lanes leaving at the kill keep their quad partners (#3535). Part of the shader translation. `off` is the way back |
| `hdr`, `hdr_paper_white` | `off` or `on`; `default` or 80 to 500 | HDR10 output, experimental. The washed-out picture and the black loading screens are handled since test 24 (larp-amd #1056), but it has not been played here, above all not with XeSS frame generation: `off` by default |
| `join_wake`, `job_futex` | `on` or `off` (`join_wake`: also `report`) | The game's job threads woken when the main thread waits for them, and put to sleep without Windows events (vodka #512 and #513). `off` is the way back |
| `lighting_first` | `on` or `off` | Each frame's lighting job taken first (Edynu). `off` is the way back |
| `opt_hoist`, `opt_guarded` | `off` or `on` | Two more clean-up passes over the translated shaders (#5949, #5974). `on` here. Part of the shader translation. `off` is the way back |
| `native_half_ops` | `off` or `on` | The 16-bit math of the console's shaders in real 16 bits on the card (larp-amd's own switch). `on` here. Part of the shader translation. `off` is the way back |
| `heap_ahead` | `on` or `off` | The once-a-frame buffer update prepared by a thread of larp's (own patch). `off` is the way back |
| `mips_batch` | `on` or `off` | Streamed textures copied as one batch (#4404, #5399). `off` is the way back |
| `tex_ahead` | `on` or `off` | Streamed textures made as soon as the game asks for them (own patch, after missionaryj). `off` is the way back |
| `apu_ahead` | `on` or `off` | The game's sound decoded on a thread of its own (Edynu). `off` is the way back |
| `dsp_fft` | `on` or `off` | Faster echo of telephones and speakers (#1824). `off` is the way back |

The launcher also keeps the log of the session before, since test 24, as `logs\play-<date and time it ended>.log`, with that session's options.

## The settings files

They are laid out as in the game folder:

| In this repository | Role |
|---|---|
| [`bin/launch.ps1`](bin/launch.ps1) | larp-amd 4.6.1's launcher, with the own keys |
| [`options.ini`](options.ini) | Launch options: 60 FPS at most, XeSS 2x frame generation, `pipeline_wait = 8`, `game_taa = keep`, `defer_lists = on`, `fast_legacy_mul = on`, `upscaler_scale = 0.75`, `gpu_debug = off` |
| [`data/7952987A/settings.ini`](data/7952987A/settings.ini) | The game's graphics settings, which the F10 menu also changes |

Adapt `resolution = 3440x1440` to your screen. `language = en` sets larp's menus in English; change it to your language if you like (`fr`, `de`, `pl`, `tr`, `zh-CN`, `zh-TW`). The game's own language does not come from these files.

## Visual settings: differences from larp-amd

<!-- reglages:debut -->
larp-amd 4.6.1 ships no `settings.ini`: the game keeps its console (Series X) values and larp its own defaults. Here, setting by setting, is everything this fork changes in the picture. The rest is identical to larp-amd. Since test 5, no setting goes above the game's own value on the console (Series X). Since stable 7, only four stay below it: fog and light shafts, their lighting, the grass distance and the small objects threshold.

**Sharper or more detailed than larp-amd**

| Setting | larp-amd | This fork | Effect |
|---|---|---|---|
| Render size under FSR | performance: 0.5, about 1720x720 | 0.75 (`upscaler_scale`, in `options.ini`), 2580x1080 | Finer picture. The console renders 1440 lines |

**Less sharp or less detailed than larp-amd, for FPS**

| Setting | larp-amd | This fork |
|---|---|---|
| Game anti-aliasing under FSR (`game_taa`, in `options.ini`) | off: sharper picture | kept: less shimmering, slightly softer picture |
| Small objects threshold: size under which they are not drawn (`small_cull_threshold`) | 1 | 4: fewer small objects far away |
| Volumetrics: fog, light shafts (`volumetrics_quality`) | custom, a console-only level | low |
| Volumetric lighting (`volumetrics_lighting_quality`) | medium | low |
| Grass distance (`grass_lod`) | 1 | 0.25 |

**Other differences**

| Setting | larp-amd | This fork |
|---|---|---|
| Frame generation (`xess_fg`, in `options.ini`) | none, except from the F10 menu | XeSS 2x: one generated frame for each game frame |
| Frame cap (`frame_rate`, in `options.ini`) | 30 FPS, the game's value, adjustable in F10 | 60 FPS |
| Pipeline wait (`pipeline_wait`, in `options.ini`) | full | 8 milliseconds at most: fewer stutters, but an object whose pipeline is not ready may miss a frame |
| Output resolution (`resolution`) | 3840x2160, the console's | 3440x1440, the screen's |
| HUD placement (`hud_placement`) | centred in 16:9 | at the screen edges |
| Virtual HUD (`virtual_hud`, in `options.ini`) | off: at the screen edges, only the minimap moves | on: the game itself lays out the whole HUD at the screen edges, blurred backdrops and icons included |
| Window (`borderless`) | as it is | borderless fullscreen |
| Vignette (`vignette`) | darkened corners and edges of the picture | off: normal brightness up to the edges |

Three settings are written at the console's value, so they make no difference: terrain shadows (0), the map's MSAA (off) and textures at speed (`texture_speed_drop = on`: lowered while the camera moves fast, as on the console). All the others stay at `default`, as in larp-amd: FSR sharpening (off; the console applies none), ray-traced dynamic shadows (on, as on the console), depth of field and film grain (drawn as on the console), mirrors, particles, skin, hair, fur, relief on flat surfaces, deforming ground, the day and night cycle, sun and local light shadows, grass shadows, shadows of transparent surfaces and their tinted shadows, particle shadows, lighting, tessellation, decals, light through thin surfaces (leaves, cloth), screen-space reflection and occlusion samples, hair memory, water (quality, lighting, waves, reflections), trees, object and texture distances, texture upgrades per frame, impostors, anisotropic filtering, reflections, water reflections in screen space, motion blur (on, as on the console, since test 10), lens flares (`lens_flares`), global illumination, and so on.
<!-- reglages:fin -->

## Install

1. Install [larp-amd 4.6.1](https://github.com/iceboerg00/larp-amd/releases/tag/amd-4.6.1) by following its instructions.
2. Get this version, either:
   - **the simplest way**: download the ZIP of the latest version from the [Releases](https://github.com/Jarvis-69/larp-amd-rx6000-21x9-custom/releases). It holds `bin\larp.exe`, the replacement shaders and the three settings files;
   - **or** build it (see below). `target\release\larp.exe` goes into `bin\`, the content of `target\shader-replace\` into `bin\shader-replace\`, and the three settings files of this repository to their places.
3. First back up your `bin\larp.exe`, `bin\launch.ps1`, `options.ini` and `data\7952987A\settings.ini`. Then copy the new files over the larp-amd 4.6.1 folder. Adapt `resolution` and `language` in `settings.ini`.
4. At the first launch, all shaders are rebuilt, because the translator changed (#833, #911, #1396, #5514 to #5519, since tests 11 and 12 #5294 and #3458, in stable 6 #2998, #3260, #3261, #3535, #5508, Edynu's passes and the fast multiply, and in stable 7 the translator's pull requests of tests 20 and 21 and `native_half_ops`). Allow 20 to 40 minutes on the title screen (15 to 18 minutes with a Ryzen 9 5900X). Later launches are quick. Coming from stable 6, they are rebuilt too: stable 7 changes the translator.

## Build

You need Rust (the version is pinned by `rust-toolchain.toml`) and the Windows SDK's dxc compiler, for the replacement shaders and the FSR frame generation passes. The first build downloads a few source files of FidelityFX SDK v2.4.0 with curl, checked against their blake3, for those passes. To build offline, run `tools/fetch-ffx.ps1` first, or name an SDK checkout in `LARP_FFX_DIR`.

```powershell
cargo build --release -p larp
```

## Caution

- Do not change the upscaler mode in F10 during a session. Change it, then restart the game. Otherwise the rendering degrades until the next start (see [#717](https://github.com/iceboerg00/larp-amd/issues/717)): in tests 13, 14 and 16, each change gave memory errors in the log and freezes of 1 to 3 seconds.
- Keep `fg_proxy = off`. FSR frame generation through AMD's swap chain crashed the RX 6900 XT twice. FSR with larp's pacing looked choppier, even with the fixes of test 15. XeSS remains the best choice on this card.
- HDR10 output (`hdr = on`) has not been played here since its fix, above all not with XeSS frame generation: keep `off`, or try it knowing that.
- If the card crashes ("device removed", "device hung"), set `gpu_debug = on` for the next start: the log then names the shader, and larp-amd's crash fix can learn it. It is off here since stable 7, for the processor's sake.
- If black blocks appear, set `fast_legacy_mul = off` (the shaders are then translated again once).
- Download larp and larp-amd only from their official GitHub pages.
- Never run a command found in an issue comment, such as `iex (irm ...)`. Trapped comments of this kind circulate under LarpCity's issues.

## Versions

| Version | Type | Date | Content |
|---|---|---|---|
| [amd-4.6.1-stable.1](https://github.com/Jarvis-69/larp-amd-rx6000-21x9-custom/releases/tag/amd-4.6.1-stable.1) | stable | 2026-12-09 | larp-amd 4.6.1 + PRs #832 to #835, #661, #720, #873 and #444, cursor hidden with a gamepad |
| [amd-4.6.1-custom.1](https://github.com/Jarvis-69/larp-amd-rx6000-21x9-custom/releases/tag/amd-4.6.1-custom.1) | test | 2026-12-09 | The stable + #134, #911, 16x anisotropy and per-pixel effects at the console's values |
| [amd-4.6.1-test.2](https://github.com/Jarvis-69/larp-amd-rx6000-21x9-custom/releases/tag/amd-4.6.1-test.2) | test | 2026-12-09 | Test 1 without the hidden cursor, with the balanced render (0.58), the console's sun shadows and the object detail distance at 1.5 |
| [amd-4.6.1-test.3](https://github.com/Jarvis-69/larp-amd-rx6000-21x9-custom/releases/tag/amd-4.6.1-test.3) | test | 2026-12-09 | Test 2 + 11 LarpCity PRs (submissions to the card, texture streaming, shadows), 16x anisotropy for the shaders' filters too, depth of field, vignette and film grain off (F10 switches) |
| [amd-4.6.1-stable.2](https://github.com/Jarvis-69/larp-amd-rx6000-21x9-custom/releases/tag/amd-4.6.1-stable.2) | stable | 2026-12-09 | Test 3 + larp.exe DPI aware (sharp window at any display scale, no more one-pixel bar) and textures kept rising at speed |
| [amd-4.6.1-stable.3](https://github.com/Jarvis-69/larp-amd-rx6000-21x9-custom/releases/tag/amd-4.6.1-stable.3) | stable | 2026-12-09 | Stable 2 with larp's menus in English in the supplied `settings.ini` (`language = en`) |
| [amd-4.6.1-test.10](https://github.com/Jarvis-69/larp-amd-rx6000-21x9-custom/releases/tag/amd-4.6.1-test.10) | test | 2026-12-10 | Stable 3 + the local tests 5 to 9, never published: no partial black bars in cutscenes (#3108), the whole HUD at the screen edges, no setting above the console's (Series X) value; the game's command lists translated by larp's threads (#3863), fewer and steadier submissions (Track A, #2581, #3326 and others), #1396, XeSS frame generation on its own queue (#4487), uploads on the graphics queue. Then 4 exact translator PRs (#5514 to #5519). Shaders are rebuilt at the first launch |
| [amd-4.6.1-stable.4](https://github.com/Jarvis-69/larp-amd-rx6000-21x9-custom/releases/tag/amd-4.6.1-stable.4) | stable | 2026-12-10 | Test 10 + the local tests 11 to 14, never published: textures kept compressed (#5502), barriers on the depth twins alone (#5501), table constants through root views (#3458, with its review fix), static ray tracing structures built for faster rays (#5498), processor-side PRs (#5573, #5646), a barrier against the flickering windows of closed interiors at night (#5243), part of #5294. Shaders are rebuilt at the first launch |
| [amd-4.6.1-stable.5](https://github.com/Jarvis-69/larp-amd-rx6000-21x9-custom/releases/tag/amd-4.6.1-stable.5) | stable | 2026-12-11 | Stable 4 + the local tests 15 and 16, never published: the buffers of larp's copies kept in a pool against hitches (larp-amd #1022), and for FSR frame generation an even rhythm (larp-amd #997) and fixes for the screen edges, the car and its shadow (LarpCity #3968, #3969, #4130). The settings in use: FSR sharpening off, local shadows, tessellation, decals and more at the console's values, water and a few effects lower. No shader rebuild coming from stable 4 |
| [amd-4.6.1-portwatch.1](https://github.com/Jarvis-69/larp-amd-rx6000-21x9-custom/releases/tag/amd-4.6.1-portwatch.1) | PortWatch (pre-release) | 2026-12-11 | Stable 5's code with the settings of the PortWatch Lab's test method: 3840x2160 output, FSR Quality (2560x1440 rendered), no frame generation |
| [amd-4.6.1-stable.6](https://github.com/Jarvis-69/larp-amd-rx6000-21x9-custom/releases/tag/amd-4.6.1-stable.6) | stable | 2026-12-11 | Stable 5 + the local tests 17 to 19, never published: the fast multiply with vodka's guard (`fast_legacy_mul`, on), Edynu's register-saving translator passes, waves of 32 for compute shaders on AMD (#5508), cut-out edges that keep their quad partners (#3535), water reflection tiles no longer dropped (#3785), no more rectangles in the sky (#2998), the mirror makeup fixed (#3260, #3261). Water quality and trees at the console's values. Shaders are rebuilt at the first launch |
| [amd-4.6.1-portwatch.2](https://github.com/Jarvis-69/larp-amd-rx6000-21x9-custom/releases/tag/amd-4.6.1-portwatch.2) | PortWatch (pre-release) | 2026-12-11 | Stable 6's code with the settings of the PortWatch Lab's test method: 3840x2160 output, FSR Quality (2560x1440 rendered), no frame generation |
| [amd-4.6.1-stable.7](https://github.com/Jarvis-69/larp-amd-rx6000-21x9-custom/releases/tag/amd-4.6.1-stable.7) | stable | 2026-12-12 | Stable 6 + the local tests 20, 21, 24 and 25, never published, for the dense city, where the processor is the limit: the buffer update prepared by a thread of larp's (`heap_ahead`), streamed textures made earlier and copied as one batch (`tex_ahead`, `mips_batch`), the lighting job first (`lighting_first`), quicker job threads (`join_wake`, `job_futex`), sound decoded on its own thread (`apu_ahead`, `dsp_fft`), translator fixes. Thirteen more effects at the console's values, a 0.75 render scale, `gpu_debug` off. Shaders are rebuilt at the first launch. Code in the [`stable`](https://github.com/Jarvis-69/larp-amd-rx6000-21x9-custom/tree/stable) branch |
| [amd-4.6.1-portwatch.3](https://github.com/Jarvis-69/larp-amd-rx6000-21x9-custom/releases/tag/amd-4.6.1-portwatch.3) | PortWatch (pre-release) | 2026-12-12 | Stable 7's code with the settings of the PortWatch Lab's test method: 3840x2160 output, FSR Quality (2560x1440 rendered), no frame generation. Code in the [`portwatch`](https://github.com/Jarvis-69/larp-amd-rx6000-21x9-custom/tree/portwatch) branch |

A new feature first goes through a test version. It joins the stable one once played without trouble.

Releases are automatic. A tag `amd-4.6.1-test.N` (on `main`), `amd-4.6.1-stable.N` (on `stable`) or `amd-4.6.1-portwatch.N` (on `portwatch`) pushed to GitHub starts the [Release](.github/workflows/release.yml) workflow. It builds the tag's code on a GitHub Windows server, with the Rust version of `rust-toolchain.toml` and the DXC 1.9.2602 shader compiler, the same as for the tested build. It then makes the ZIP and publishes the release. The notes come from `tools/custom-release/notes/<tag>.md`, followed by the [Visual settings](#visual-settings-differences-from-larp-amd) section of this README. A test or a PortWatch build is published as a pre-release, a stable as the latest release.

To publish, once the version's notes are committed, from a clean repository on the right branch:

```powershell
powershell -ExecutionPolicy Bypass -File tools\custom-release\publier.ps1 -Canal test
```

The script takes the next number, sets the tag, pushes the branch and the tag, then waits for the release and gives its address.

## Credits and license

All the groundwork belongs to the [larp](https://github.com/larpcity/larp) and [larp-amd](https://github.com/iceboerg00/larp-amd) teams, and to the authors of the pull requests listed above. This repository is only an assembly and a tuning.

Fork maintained by [Jarvis-69](https://github.com/Jarvis-69), with [Claude](https://www.anthropic.com/claude) (Anthropic) for the pull request integration, the own patches, the measurements and this documentation. larp-amd's original README is [on its repository](https://github.com/iceboerg00/larp-amd#readme), and its documentation is in [`docs/`](docs/).

The license is larp's: [GPL-3.0-or-later](LICENSE).

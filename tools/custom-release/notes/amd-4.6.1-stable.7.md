# RX 6000 · 21:9 · stable 7 (more FPS in the dense city, finer picture)
**Stable** version of larp-amd 4.6.1 for Radeon RX 6000 cards and 21:9 screens: stable 6, plus the local tests 20, 21, 24 and 25, which were not published as tests.

> Played on an RX 6900 XT at 3440x1440 with the supplied files: this code, test 25's, for 6 minutes in the city, without a crash and without an error in the log; test 24's code for 7 minutes and test 21's for an hour before it. The two newest changes (`heap_ahead`, `mips_batch`) therefore have little play time behind them: each can be turned off on its own.

### New since stable 6
In the dense city, the processor is the limit, not the card. Most of this version takes work off it.

**FPS**
- **The buffer update prepared ahead** (`heap_ahead`, own patch after an idea of [Edynu](https://github.com/Edynu/larp-amd-rdna)'s): once a frame, larp brings up to date the buffers that the game's shaders pick by number. It did so on one of the game's own threads, for about 13% of the time in a dense city. A thread of larp's now prepares it all along the frame, and about 1% is left. It builds on missionaryj's lighter version of that update, and on LarpCity [#2839](https://github.com/larpcity/larp/pull/2839) (TreXito), [#4136](https://github.com/larpcity/larp/pull/4136) (haroldrc) and [#4910](https://github.com/larpcity/larp/pull/4910) (s3lverd).
- **The lighting job first** (`lighting_first`, Edynu): each frame's longest job starts first instead of near the end. Edynu measured 45 to 52 FPS in a corner of the city, on a Ryzen 9 5900X and an RX 6900 XT.
- **Quicker job threads** (`join_wake`, `job_futex`; [vodka #512](https://github.com/skuza-oss/vodka/pull/512) and [#513](https://github.com/skuza-oss/vodka/pull/513), MunchkinSlayer, after LarpCeption).
- **Sound off the game's threads** (`apu_ahead`, Edynu), and the echo of telephones, televisions and speakers computed 2 to 3 times as fast (`dsp_fft`, [LarpCity #1824](https://github.com/larpcity/larp/pull/1824), ExzoTikStyle, with [#5132](https://github.com/larpcity/larp/pull/5132), liam-mcelhaney122).
- **`gpu_debug` off**: the crash records add work to every list of commands. See Known issues if your card crashes.

**Hitches**
- **Streamed textures made earlier** (`tex_ahead`, own patch on top of LarpCity #3092, after missionaryj's lisan-al-gaib): as soon as the game asks for them, up to 4,096 ahead instead of 256.
- **Streamed textures copied as one batch** (`mips_batch`; [LarpCity #4404](https://github.com/larpcity/larp/pull/4404), RodriMora, and [#5399](https://github.com/larpcity/larp/pull/5399), Baichuan), instead of one by one, when thousands arrive at once while driving or turning fast.

**Picture**
- **A 0.75 render scale** (`upscaler_scale`): 2580x1080 rendered instead of 2288x960, 27% more pixels.
- **Thirteen more effects at the console's values** (`settings.ini`): mirrors, particles, grass shadows, skin, hair, fur, relief on flat surfaces, deforming ground, the day and night cycle, the water's lighting, simulation, waves and reflections. Only four settings stay below the console.
- **Translator fixes**: LarpCity [#5918](https://github.com/larpcity/larp/pull/5918), [#4916](https://github.com/larpcity/larp/pull/4916), [#5980](https://github.com/larpcity/larp/pull/5980), [#5970](https://github.com/larpcity/larp/pull/5970), [#5323](https://github.com/larpcity/larp/pull/5323) and [#3832](https://github.com/larpcity/larp/pull/3832), and leaner shaders with [#5949](https://github.com/larpcity/larp/pull/5949), [#5974](https://github.com/larpcity/larp/pull/5974), [#5517](https://github.com/larpcity/larp/pull/5517) and real 16-bit math (`opt_hoist`, `opt_guarded`, `native_half_ops`).

Each new behaviour has a key in `options.ini` to turn it back off. The launcher also keeps the log of the session before, as `logs\play-<date and time it ended>.log`.

### Measurements (RX 6900 XT, Ryzen 9 5900X, 3440x1440, the supplied files)
Stable 7: 31.3 FPS rendered on average over 6 minutes (9,300 objects per frame in median), 32.3 at equal load (7,000 objects), 62.3 FPS shown with XeSS 2x.

In the dense city, with the same picture settings in the three versions:

| Version | At 10,000 objects per frame, processor-limited | Over 11,000 objects per frame |
|---|---|---|
| Test 21 | 27.0 FPS | 26.0 FPS |
| Test 24 | 29.6 FPS | 28.1 FPS |
| Test 25, this code | 30.8 FPS | 30.3 FPS |

Two free-play sessions of the same version can differ by 1 to 2 FPS, and those of tests 24 and 25 are short: take the trend, not the decimals. Stable 6 gave 33.4 in median in lighter places (6,700 objects per frame), with 2288x960 rendered and the thirteen effects above lower.

### Known issues
- The water, the lights and the shadows can still show defects, such as smeared shadows. They were there before this version.
- Changing the upscaler mode in F10 during a session gives memory errors in the log and freezes of 1 to 3 seconds ([larp-amd #717](https://github.com/iceboerg00/larp-amd/issues/717)): change it, then restart the game.
- If the card crashes ("device removed", "device hung"), set `gpu_debug = on` in `options.ini` for the next start: the log then names the shader, and larp-amd's crash fix can learn it.
- HDR10 output (`hdr = on`): the washed-out picture and the black loading screens are handled by [larp-amd #1056](https://github.com/iceboerg00/larp-amd/pull/1056), but it has not been played here, above all not with XeSS frame generation. It stays `off`.

### Install
1. Install [larp-amd 4.6.1](https://github.com/iceboerg00/larp-amd/releases/tag/amd-4.6.1).
2. First back up your `bin\larp.exe`, `bin\launch.ps1`, `options.ini` and `data\7952987A\settings.ini`.
3. Copy the content of the ZIP over the folder, then adapt `resolution` and `language` in `settings.ini`.
4. All shaders are rebuilt at the first launch, coming from any version, stable 6 included: the translator changed. Allow 20 to 40 minutes on the title screen (15 to 18 minutes with a Ryzen 9 5900X).

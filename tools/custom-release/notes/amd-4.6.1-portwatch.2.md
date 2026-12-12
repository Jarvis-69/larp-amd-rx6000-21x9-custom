# RX 6000 · PortWatch Lab 2 (stable 6 with the Lab's test settings)
**Pre-release** for the PortWatch Lab's test method: the code of [stable 6](https://github.com/Jarvis-69/larp-amd-rx6000-21x9-custom/releases/tag/amd-4.6.1-stable.6), unchanged, with the settings the Lab asks for. For everyday play on a 21:9 screen, take stable 6.

### Settings for the Lab
- **Output 3840x2160** (`resolution` in `settings.ini`). On a smaller screen, first turn on Virtual Super Resolution in AMD Software and set Windows to 3840x2160, as the Lab's method asks.
- **FSR in Quality mode**: 2560x1440 rendered, the console's render size.
- **No frame generation** (`frame_generation = off` in `settings.ini`, `xess_fg = off` in `options.ini`): every frame counted is one the card renders.
- Everything else is stable 6's: the game's effects at or below the console's (Series X) values, as listed below, the 60 FPS cap, `pipeline_wait = 8`, the game's anti-aliasing kept under FSR, and the fast multiply (`fast_legacy_mul = on`).

### New since PortWatch Lab 1
Stable 6's code: the fast multiply with the guard of skuza-oss's vodka, Edynu's register-saving translator passes, waves of 32 for compute shaders on AMD (LarpCity #5508), cut-out edges that keep their quad partners (#3535), water reflection tiles no longer dropped (#3785), no more rectangles in the sky (#2998), the mirror makeup fixed (#3260, #3261). Water quality and trees at the console's values. Details in the [stable 6 notes](https://github.com/Jarvis-69/larp-amd-rx6000-21x9-custom/releases/tag/amd-4.6.1-stable.6).

### Measurements
Not measured yet with these settings. For reference, on the same PC (RX 6900 XT, Ryzen 9 5900X), under the same method:
- PortWatch Lab 1 (stable 5's code): 28.2 FPS on average and 12.6 FPS for the 1% lows, over 6.7 minutes in the world;
- larp-amd 4.6.1 with its own defaults: 22.6 FPS on average and 10.3 FPS for the 1% lows, over 11.8 minutes in the world.

And stable 6 at 3440x1440 (2288x960 rendered): 33.4 FPS rendered in median over 17 minutes.

### Known issues
- Changing the upscaler mode in F10 during a session gives memory errors in the log and freezes of 1 to 3 seconds ([larp-amd #717](https://github.com/iceboerg00/larp-amd/issues/717)): change it, then restart the game.
- Shadows can still look a little smeared.
- HDR10 output does not work with this game yet: keep `hdr = off`.

### Install
1. Install [larp-amd 4.6.1](https://github.com/iceboerg00/larp-amd/releases/tag/amd-4.6.1).
2. First back up your `bin\larp.exe`, `bin\launch.ps1`, `options.ini` and `data\7952987A\settings.ini`.
3. Copy the content of the ZIP over the folder. Keep `resolution = 3840x2160` for the Lab's method; `language` in `settings.ini` sets larp's menus.
4. Coming from stable 6, the shaders are not rebuilt: the translator is the same. Coming from an older version, PortWatch Lab 1 included, all shaders are rebuilt at the first launch, 20 to 40 minutes on the title screen (15 to 18 minutes with a Ryzen 9 5900X).

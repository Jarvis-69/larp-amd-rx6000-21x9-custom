larp-amd RX 6000 · 21:9 · custom - version {VERSION}
https://github.com/Jarvis-69/larp-amd-rx6000-21x9-custom

Personal build of larp-amd 4.6.1, tuned for Radeon RX 6000 cards and 21:9 screens.
This is not an official larp-amd release.

INSTALL
1. Install larp-amd 4.6.1: https://github.com/iceboerg00/larp-amd/releases/tag/amd-4.6.1
2. First back up your files: bin\larp.exe, bin\launch.ps1, options.ini
   and data\7952987A\settings.ini.
3. Copy the content of this ZIP over the larp-amd 4.6.1 folder.
4. In data\7952987A\settings.ini, adapt resolution (3440x1440 here). language (en here)
   sets larp's menus; change it to your language if you like.
5. At the first launch, all shaders are rebuilt: allow 20 to 40 minutes
   on the title screen. Later launches are quick.

CONTENT
- bin\larp.exe: larp-amd 4.6.1 + PRs #832, #833, #834, #835, #661, #720, #873, #444, #134,
  #911, #997, #1022 (copy buffers kept in a pool, against hitches) and #1056 (HDR10 output,
  off by default), + LarpCity PRs
  (submissions to the card, texture streaming, shadows, screen effect switches, the
  game's command lists translated by larp's threads, barriers, ray tracing, XeSS frame
  generation on its own queue, shader translator, compressed textures kept, table
  constants through root views, flickering windows, FSR frame generation fixes,
  rectangles in the sky, mirror makeup, water reflection tiles, cut-out edges, waves
  of 32 on AMD, streamed textures copied as one batch, a lighter buffer update, faster
  echo of telephones and speakers), + Edynu's translator passes (fewer registers on AMD),
  lighting job first and sound on its own thread, + vodka's guard of the fast multiply
  (fast_legacy_mul) and quicker job threads, + missionaryj's lighter buffer update,
  + a buffer update prepared ahead by a thread of larp's (heap_ahead), streamed textures
  made as soon as the game asks for them (tex_ahead),
  + a floor for the anisotropic filtering (anisotropy key), the object detail distance
  hold (lod_scale), DPI awareness (sharp window at any display scale), an F10 switch
  for textures at speed (texture_speed_drop) and uploads on the graphics queue.
- bin\shader-replace\: the replacement shaders built with this version.
- bin\launch.ps1: the launcher, with the upscaler_scale, anisotropy, card_times, virtual_hud,
  defer_lists, coalesce_sends, skip_untouched_lists, copies_on_graphics, xefg_queue,
  keep_compression, scoped_twin_barriers, direct_constants, rt_fast_trace,
  window_cull_order, exp_copy_pool, fast_legacy_mul, amd_wave32_cs, kills_go_on,
  hdr, hdr_paper_white, join_wake, job_futex, lighting_first, opt_hoist, opt_guarded,
  native_half_ops, heap_ahead, mips_batch, tex_ahead, apu_ahead and dsp_fft keys. It keeps
  the log of the session before as logs\play-<date and time it ended>.log.
- options.ini: XeSS 2x, pipeline_wait 8, game_taa keep, defer_lists on,
  fast_legacy_mul on, upscaler_scale 0.75 (2580x1080 rendered at 3440x1440),
  gpu_debug off.
- data\7952987A\settings.ini: the game's graphics settings in use on the author's PC,
  none above the console's (Series X) value. Their differences from larp-amd are listed in the repository's
  README (Visual settings section).

CAUTION
- Do not change the upscaler mode in F10 during a session: change it,
  then restart the game.
- Keep fg_proxy = off: frame generation through AMD's swap chain crashed an RX 6900 XT.
- HDR10 output (hdr = on) has not been played here since its fix: keep hdr = off,
  or try it knowing that.
- If the card crashes ("device removed", "device hung"), set gpu_debug = on for the
  next start: the log then names the shader, and larp-amd's crash fix can learn it.
- If black blocks appear, set fast_legacy_mul = off (the shaders are then
  translated again once).

Source code: tag {VERSION} of the repository above. License: GPL-3.0-or-later.

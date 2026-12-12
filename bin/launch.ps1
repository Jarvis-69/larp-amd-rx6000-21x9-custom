# Starts the game with the program in this folder, in its window, and waits for it to end. Started by
# series-x.cmd (the game sees an Xbox Series X) and series-s.cmd (which passes -SeriesS); both hand on
# -Intro, which keeps the game's intro video.
#
# The game's folder is read from game-dir.txt (configure.cmd writes it), the frame-rate cap and the
# stream budget from options.ini, both in the package's folder, at each launch. The shader cache, the
# game's saves and settings, and the log stay there too: cache\, data\, logs\play.log (written anew at
# each launch; the one before is kept as logs\play-<date and time it ended>.log).
param([switch]$Intro, [switch]$SeriesS)
$ErrorActionPreference = 'Stop'
$bin = $PSScriptRoot
$here = Split-Path -Parent $bin

$gameFile = Join-Path $here 'game-dir.txt'
if (-not (Test-Path $gameFile)) { throw 'no game-dir.txt: run configure.cmd first' }
$gameDir = (Get-Content $gameFile -TotalCount 1).Trim()
$title = Join-Path $gameDir 'game_scarlett_master.exe'
if (-not (Test-Path $title)) { throw "no game at ${title}: run configure.cmd again" }

# options.ini: `key = value` lines, `;` starts a comment. A key left out keeps the value below.
$ini = Join-Path $here 'options.ini'
$opt = @{ frame_rate = 'default'; stream_budget = 'default'; wave_lanes = 'default'; darner_mouse = 'default'; fsr_fg_version = 'default'; gpu_debug = 'on'; mesh_counts = 'default'; heap_first_lane = 'default'; audio_gain = 'default'; audio_reverb = 'on'; byte_views = 'default'; shader_replace = 'on' ; pipeline_wait = 'full'; cpu_cores = 'fast'; compile_threads = 'max'; leave_out = 'none'; fg_hudless = 'on'; heap_nonuniform = 'default'; no_live_quads = 'default'; amd_leave_out = 'default'; defer_discards = 'off'; pipeline_hold = 'all'; fg_proxy = 'off'; antilag2 = 'menu'; xess_fg = 'off'; game_taa = 'auto'; prompts = 'auto'; bindings_only = 'off'; virtual_hud = 'off'; upscaler_scale = 'default'; card_times = 'off'; anisotropy = 'default'; defer_lists = 'off'; coalesce_sends = 'on'; skip_untouched_lists = 'on'; copies_on_graphics = 'on'; xefg_queue = 'compute'; keep_compression = 'on'; scoped_twin_barriers = 'on'; direct_constants = 'on'; rt_fast_trace = 'on'; window_cull_order = 'on'; exp_copy_pool = 'on'; fast_legacy_mul = 'off'; hdr = 'off'; hdr_paper_white = 'default'; amd_wave32_cs = 'on'; kills_go_on = 'on'; join_wake = 'on'; job_futex = 'on'; opt_hoist = 'off'; opt_guarded = 'off'; native_half_ops = 'off'; lighting_first = 'on'; heap_ahead = 'on'; mips_batch = 'on'; tex_ahead = 'on'; apu_ahead = 'on'; dsp_fft = 'on' }
if (Test-Path $ini) {
    foreach ($line in Get-Content $ini) {
        $t = ($line -replace '[;#].*$', '').Trim()
        if (-not $t) { continue }
        $k, $v = $t -split '=', 2 | ForEach-Object { $_.Trim().ToLowerInvariant() }
        if ($null -eq $v -or -not $opt.ContainsKey($k)) { throw "${ini}: not an option: $line" }
        $opt[$k] = $v
    }
}
if ($opt['frame_rate'] -notin 'default', '30', '40', '60') {
    throw "${ini}: frame_rate is default, 30, 40 or 60, not $($opt['frame_rate'])"
}
if ($opt['stream_budget'] -notmatch '^(default|[1-9][0-9]{0,6})$') {
    throw "${ini}: stream_budget is default or a number of MB (as 2000), not $($opt['stream_budget'])"
}
if ($opt['wave_lanes'] -notin 'default', '32', '64') {
    throw "${ini}: wave_lanes is default, 32 or 64, not $($opt['wave_lanes'])"
}
if ($opt['darner_mouse'] -notin 'default', 'off', 'on') {
    throw "${ini}: darner_mouse is default, off or on, not $($opt['darner_mouse'])"
}
if ($opt['fsr_fg_version'] -notin 'default', '3.1', '4.0') {
    throw "${ini}: fsr_fg_version is default, 3.1 or 4.0, not $($opt['fsr_fg_version'])"
}
if ($opt['gpu_debug'] -notin 'off', 'on') {
    throw "${ini}: gpu_debug is off or on, not $($opt['gpu_debug'])"
}
if ($opt['pipeline_wait'] -notmatch '^(full|[1-9][0-9]?)$') {
    throw "${ini}: pipeline_wait is full or a number of milliseconds (as 8), not $($opt['pipeline_wait'])"
}
if ($opt['cpu_cores'] -notin 'fast', 'free', 'title') {
    throw "${ini}: cpu_cores is fast, free or title, not $($opt['cpu_cores'])"
}
if ($opt['compile_threads'] -notmatch '^(default|low|medium|high|max|[1-9]|[12][0-9]|3[0-2])$') {
    throw "${ini}: compile_threads is default, max or a number from 1 to 32, not $($opt['compile_threads'])"
}
if ($opt['leave_out'] -notmatch '^(none|[0-9a-f]{16}(,[0-9a-f]{16})*)$') {
    throw "${ini}: leave_out is none or shader hashes of 16 hex digits separated by commas, not $($opt['leave_out'])"
}
if ($opt['fg_hudless'] -notin 'off', 'on') {
    throw "${ini}: fg_hudless is off or on, not $($opt['fg_hudless'])"
}
if ($opt['heap_nonuniform'] -notmatch '^(default|off|on|(default,)?[0-9a-f]{16}(,[0-9a-f]{16})*)$') {
    throw "${ini}: heap_nonuniform is default, on, off or shader hashes of 16 hex digits separated by commas, not $($opt['heap_nonuniform'])"
}
if ($opt['no_live_quads'] -notmatch '^(default|off|all|[0-9a-f]{16}(,[0-9a-f]{16})*)$') {
    throw "${ini}: no_live_quads is default, off, all or shader hashes of 16 hex digits separated by commas, not $($opt['no_live_quads'])"
}
if ($opt['amd_leave_out'] -notmatch '^(default|off|on|((default|on),)?[0-9a-f]{16}(,[0-9a-f]{16})*)$') {
    throw "${ini}: amd_leave_out is default, off, on or shader hashes of 16 hex digits separated by commas, not $($opt['amd_leave_out'])"
}
if ($opt['pipeline_hold'] -notin 'all', 'drawn') {
    throw "${ini}: pipeline_hold is all or drawn, not $($opt['pipeline_hold'])"
}
if ($opt['fg_proxy'] -notin 'off', 'on') {
    throw "${ini}: fg_proxy is off or on, not $($opt['fg_proxy'])"
}
if ($opt['prompts'] -notin 'auto', 'keys', 'playstation', 'xbox') {
    throw "${ini}: prompts is auto, keys, playstation or xbox, not $($opt['prompts'])"
}
if ($opt['bindings_only'] -notin 'off', 'on') {
    throw "${ini}: bindings_only is off or on, not $($opt['bindings_only'])"
}
if ($opt['game_taa'] -notin 'auto', 'keep') {
    throw "${ini}: game_taa is auto or keep, not $($opt['game_taa'])"
}
if ($opt['xess_fg'] -notin 'off', '2', '3', '4') {
    throw "${ini}: xess_fg is off, 2, 3 or 4, not $($opt['xess_fg'])"
}
if ($opt['antilag2'] -notin 'menu', 'off', 'on') {
    throw "${ini}: antilag2 is menu, off or on, not $($opt['antilag2'])"
}
if ($opt['defer_discards'] -notin 'off', 'on') {
    throw "${ini}: defer_discards is off or on, not $($opt['defer_discards'])"
}
if ($opt['mesh_counts'] -notin 'default', 'exact') {
    throw "${ini}: mesh_counts is default or exact, not $($opt['mesh_counts'])"
}
if ($opt['heap_first_lane'] -notin 'default', 'on', 'off') {
    throw "${ini}: heap_first_lane is default, on or off, not $($opt['heap_first_lane'])"
}
if ($opt['audio_gain'] -notmatch '^(default|[0-4](\.[0-9]+)?)$') {
    throw "${ini}: audio_gain is default or a number from 0 to 4 (as 0.5), not $($opt['audio_gain'])"
}
if ($opt['audio_reverb'] -notin 'on', 'off') {
    throw "${ini}: audio_reverb is on or off, not $($opt['audio_reverb'])"
}
if ($opt['byte_views'] -notin 'default', 'off') {
    throw "${ini}: byte_views is default or off, not $($opt['byte_views'])"
}
if ($opt['shader_replace'] -notin 'on', 'off') {
    throw "${ini}: shader_replace is on or off, not $($opt['shader_replace'])"
}
# perso (test #661): the experimental virtual HUD, whole-HUD placement and scale on native output.
if ($opt['virtual_hud'] -notin 'off', 'on') {
    throw "${ini}: virtual_hud is off or on, not $($opt['virtual_hud'])"
}
# perso: render size while DLSS or FSR upscales, as a part of the output's side (0.33 to 1), between the F10 steps.
if ($opt['upscaler_scale'] -ne 'default' -and -not ($opt['upscaler_scale'] -match '^(0\.[0-9]{1,3}|1(\.0{1,3})?)$' -and [double]::Parse($opt['upscaler_scale'], [Globalization.CultureInfo]::InvariantCulture) -ge 0.33)) {
    throw "${ini}: upscaler_scale is default or a number from 0.33 to 1 (as 0.54), not $($opt['upscaler_scale'])"
}
# perso: GPU time of each part of the frame in play.log (LARP_CARD_TIMES), for one measuring session.
if ($opt['card_times'] -notin 'off', 'on') {
    throw "${ini}: card_times is off or on, not $($opt['card_times'])"
}
# perso: the least number of samples the title's anisotropic samplers filter with (LARP_ANISOTROPY), 2 to 16.
if ($opt['anisotropy'] -notin 'default', '2', '4', '8', '16') {
    throw "${ini}: anisotropy is default, 2, 4, 8 or 16, not $($opt['anisotropy'])"
}
# perso (test 6): the title's list calls translated by threads of larp (LARP_DEFER_LISTS, larpcity#3863): off, on, or auto (larp keeps the faster way).
if ($opt['defer_lists'] -notin 'off', 'on', 'auto') {
    throw "${ini}: defer_lists is off, on or auto, not $($opt['defer_lists'])"
}
# perso (test 7): the layer's helper lists joined to the submission's ExecuteCommandLists call (LARP_COALESCE_SENDS, larpcity#2581),
# and the title's untouched empty lists not sent (LARP_OPT_SKIP_UNTOUCHED_LISTS, larpcity#1230). Both on by default; off is the way back.
# perso (test 9): the bytes going up sent on the graphics queue in the submission's call, not the copy queue that it waited
# for (LARP_COPIES_ON_GRAPHICS); on by default, off is the way back.
# perso (test 11): textures the game's shaders read keep their layout, so the card keeps them compressed
# (LARP_KEEP_SHADER_RESOURCE, larpcity#5502), and depth twins ordered by barriers on them alone instead of global ones
# (LARP_SCOPED_TWIN_BARRIERS, larpcity#5501). Both on by default; off is the way back.
# perso (test 12): table constant views read at fixed offsets through root SRVs of their own (LARP_DIRECT_CONSTANTS,
# larpcity#3458; part of the shader translation, so a change rebuilds the shader cache), and static ray tracing
# structures built for fast tracing (LARP_RT_FAST_TRACE, larpcity#5498). Both on by default; off is the way back.
# perso (test 13): the title's distant-window emissive cull is followed by a barrier, so later work reads the
# window list it wrote (LARP_WINDOW_CULL_ORDER, larpcity#5243, against windows flickering at night, #3622).
# On by default; off is the way back.
# perso (test 16): host copies' buffers kept in a pool and used again instead of made and freed for each copy
# (LARP_EXP_COPY_POOL, larp-amd#1022, against the stutter when objects leave and re-enter the view).
# On by default; off is the way back.
# perso (2026-12-11): the console's legacy multiply (0 times anything is 0) translated to a plain multiply instead
# of a five-instruction guard (LARP_FAST_LEGACY_MUL, as larpcity#5136): shaders about 24% shorter, but 0 times an
# infinity or a NaN gives NaN, which can show as black blocks. Part of the shader translation: a change translates
# the shaders again once (earlier translations stay in the cache). Off by default, as on the console.
# perso (test 19): on AMD, compute shaders whose lanes are on their own declare waves of 32 (LARP_AMD_WAVE32_CS,
# larpcity#5508), and the pixel shaders larp-amd keeps from the first kill form (the AMD driver removed the device
# there) keep their quad partners past a kill (LARP_KILLS_GO_ON, larpcity#3535: no stepped outlines on alpha-tested
# edges). Both part of the shader translation; on by default, off is the way back.
# perso (test 20): the title's job workers woken when its main thread joins an unfinished task graph
# (LARP_JOIN_WAKE, vodka#512 from LarpCeption; report measures without waking) and its SysDependency workers
# woken and put to sleep through WaitOnAddress instead of events (LARP_JOB_FUTEX, vodka#513). Both byte-checked
# on this build only; on by default (as larp has them), off is the way back. Two opt-in passes of the shader
# optimizer: uniform heap handles made once above the branches and loops that use them (opt_hoist, larpcity#5949)
# and selects and and-guards simplified with the facts that guard their reads (opt_guarded, larpcity#5974);
# LARP_SHADER_OPT bits 1024 and 4096 over the default 767. Native 16-bit float math in the translated shaders
# (native_half_ops, LARP_NATIVE_HALF_OPS, larp-amd: as larpcity#5971 asks for). The last three are part of the
# shader translation (a change rebuilds the cache once); off by default, as upstream.
# perso (test 21): the frame's lighting render phase (the longest, pushed 74th of ~80) is taken first by the
# recording threads (LARP_LIGHTING_FIRST, Edynu/larp-amd-rdna 790d789b: 45 -> 52 fps on a 5900X + 6900 XT where
# the city is processor-bound). Only the order in which the threads take the jobs changes: the command lists
# are still submitted in the title's order. With it, a push onto the title's full job queue waits for room
# instead of dropping the entry (LARP_PHASE_QUEUE_WAIT, always on). Byte-checked on this build only; on by
# default (as Edynu has it), off is the way back.
# perso (tests 24 and 25): changes that take work off the processor; the picture and the shader translation do not change.
# The slots the once-a-frame pass over the buffer views shaders pick by index looks at are looked at by a thread of
# larp's all along the frame, the pass finds only the last few (LARP_HEAP_AHEAD, ours after Edynu a6bc169d; test 25; it
# takes the place of test 24's heap_pass_light, whose lighter pass is now the only one); the streamed textures' copies of
# a submission are made as one batch (LARP_MIPS_BATCH, larpcity#4404 and #5399; test 25); a streamed texture is made from
# the moment its change opens, with up to 4096 ahead instead of 256 (LARP_TEX_AHEAD, missionaryj 18138c9b over
# larpcity#3092, here since test 3); the title's audio decoder commands run on a thread of larp's (LARP_APU_AHEAD, Edynu
# 22d6eebf after bandaid); the reverb of speakers in the world uses a 1024-point real FFT (LARP_DSP_FFT, larpcity#1824).
# All on by default; off is the way back.
if ($opt['join_wake'] -notin 'on', 'off', 'report') {
    throw "${ini}: join_wake is on, off or report, not $($opt['join_wake'])"
}
foreach ($key in 'coalesce_sends', 'skip_untouched_lists', 'copies_on_graphics', 'keep_compression', 'scoped_twin_barriers', 'direct_constants', 'rt_fast_trace', 'window_cull_order', 'exp_copy_pool', 'fast_legacy_mul', 'amd_wave32_cs', 'kills_go_on', 'job_futex', 'opt_hoist', 'opt_guarded', 'native_half_ops', 'lighting_first', 'heap_ahead', 'mips_batch', 'tex_ahead', 'apu_ahead', 'dsp_fft') {
    if ($opt[$key] -notin 'on', 'off') {
        throw "${ini}: $key is on or off, not $($opt[$key])"
    }
}
# perso (test 18): HDR10 output (LARP_HDR=1) when Windows has HDR on for the display: the title gets the display's
# luminance and the swap chain presents PQ / BT.2020, as the console does in HDR. The HUD stays SDR at
# hdr_paper_white nits (LARP_HDR_PAPER_WHITE, 80 to 500, larp's default 150). Off by default; off is the way back.
if ($opt['hdr'] -notin 'on', 'off') {
    throw "${ini}: hdr is on or off, not $($opt['hdr'])"
}
if ($opt['hdr_paper_white'] -ne 'default' -and ($opt['hdr_paper_white'] -notmatch '^[0-9]{2,3}$' -or [int]$opt['hdr_paper_white'] -lt 80 -or [int]$opt['hdr_paper_white'] -gt 500)) {
    throw "${ini}: hdr_paper_white is default or a number of nits from 80 to 500, not $($opt['hdr_paper_white'])"
}
# perso (test 9): XeSS frame generation's interpolation on a compute queue of its own (larpcity#4487), or on the graphics
# queue as before (LARP_XEFG_QUEUE=graphics, the way back).
if ($opt['xefg_queue'] -notin 'compute', 'graphics') {
    throw "${ini}: xefg_queue is compute or graphics, not $($opt['xefg_queue'])"
}

# Intel XeSS frame generation: Intel's own SDK release, fetched once into bin\xess when xess_fg asks for it
# (pinned and checked against its SHA-256; not shipped: Intel's licence, and 77 MB). Only its two DLLs and the licence.
$XessUrl = 'https://github.com/intel/xess/releases/download/v3.0.2/XeSS_SDK_3.0.2.zip'
$XessSha = '88B8A373F30E33F3558A77A93E634F11B8132FC3047EA1A8EDEEAD32B8471990'
function Get-Xess {
    $dir = Join-Path $bin 'xess'
    if ((Test-Path (Join-Path $dir 'libxess_fg.dll')) -and (Test-Path (Join-Path $dir 'libxell.dll'))) { return $true }
    $tmp = Join-Path $env:TEMP "larp-xess-$(Get-Random)"
    try {
        New-Item -ItemType Directory -Force $tmp, $dir | Out-Null
        $zip = Join-Path $tmp 'xess.zip'
        Write-Host "Intel XeSS: downloading Intel's SDK once (77 MB) from github.com/intel/xess ..."
        [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
        $ProgressPreference = 'SilentlyContinue'
        Invoke-WebRequest $XessUrl -OutFile $zip -UseBasicParsing -TimeoutSec 900
        if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $XessSha) { throw 'the download is not Intel''s file (hash mismatch)' }
        Expand-Archive -LiteralPath $zip -DestinationPath (Join-Path $tmp 'x')
        foreach ($f in 'libxess_fg.dll', 'libxell.dll') { Copy-Item -LiteralPath (Join-Path $tmp "x\bin\$f") $dir -Force }
        Copy-Item -LiteralPath (Join-Path $tmp 'x\LICENSE.txt') (Join-Path $dir 'LICENSE-XeSS.txt') -Force
        $true
    } catch {
        Write-Host "Intel XeSS: not downloaded ($($_.Exception.Message)); this run uses the frame generation of F10."
        $false
    } finally { if (Test-Path -LiteralPath $tmp) { Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue } }
}
$xess = $opt['xess_fg'] -ne 'off' -and (Get-Xess)

# Only these switches: none taken over from the shell this is started in.
Get-ChildItem env:LARP_* | ForEach-Object { Remove-Item "env:$($_.Name)" }
$env:LARP_CACHE_DIR = Join-Path $here 'cache'
$env:LARP_DATA_DIR = Join-Path $here 'data'
if ($opt['frame_rate'] -ne 'default') { $env:LARP_FRAME_RATE = $opt['frame_rate'] }
$env:LARP_DLSS_PATH = Join-Path $bin 'dlss'
$env:LARP_FSR_PATH = Join-Path $bin 'fsr'
if ($opt['wave_lanes'] -ne 'default') { $env:LARP_HOST_MAX_WAVE = $opt['wave_lanes'] }
if ($opt['darner_mouse'] -eq 'on') { $env:LARP_MNK = '1' }
if ($opt['fsr_fg_version'] -ne 'default') { $env:LARP_FSR_FG_VERSION = $opt['fsr_fg_version'] }
if ($opt['gpu_debug'] -eq 'on') { $env:LARP_D3D12_DRED = '1' }
if ($opt['pipeline_wait'] -ne 'full') { $env:LARP_PIPELINE_WAIT_MS = $opt['pipeline_wait'] }
if ($opt['cpu_cores'] -ne 'fast') { $env:LARP_CORES = $opt['cpu_cores'] }
if ($opt['compile_threads'] -ne 'default') { $env:LARP_PRELOAD_THREADS = $opt['compile_threads'] }
if ($opt['leave_out'] -ne 'none') { $env:LARP_LEAVE_OUT = $opt['leave_out'] }
if ($opt['fg_hudless'] -eq 'off') { $env:LARP_FG_HUDLESS = '0' }
if ($opt['heap_nonuniform'] -ne 'default') { $env:LARP_HEAP_NONUNIFORM = $opt['heap_nonuniform'] }
if ($opt['mesh_counts'] -eq 'exact') { $env:LARP_MESH_COUNTS = 'exact' }
if ($opt['no_live_quads'] -eq 'off') { $env:LARP_NO_LIVE_QUADS = '0' }
elseif ($opt['no_live_quads'] -ne 'default') { $env:LARP_NO_LIVE_QUADS = $opt['no_live_quads'] }
if ($opt['amd_leave_out'] -ne 'default') { $env:LARP_AMD_LEAVE_OUT = $opt['amd_leave_out'] }
if ($opt['defer_discards'] -eq 'on') { $env:LARP_DEFER_DISCARDS = '1' }
if ($opt['pipeline_hold'] -eq 'drawn') { $env:LARP_PIPELINE_HOLD = 'drawn' }
if ($opt['fg_proxy'] -eq 'on') { $env:LARP_FSR_FG_PROXY = '1' }
if ($xess) { $env:LARP_XESS_FG = $opt['xess_fg']; $env:LARP_XESS_PATH = Join-Path $bin 'xess' }
if ($opt['game_taa'] -eq 'keep') { $env:LARP_KEEP_GAME_TAA = '1' }
if ($opt['bindings_only'] -eq 'on') { $env:LARP_BINDINGS_ONLY = '1' }
if ($opt['prompts'] -ne 'auto') { $env:LARP_PROMPTS = $opt['prompts'] }
if ($opt['antilag2'] -eq 'on') { $env:LARP_ANTILAG2 = '1' }
if ($opt['antilag2'] -eq 'off') { $env:LARP_ANTILAG2 = '0' }
if ($opt['heap_first_lane'] -eq 'on') { $env:LARP_HEAP_FIRST_LANE = '1' }
if ($opt['heap_first_lane'] -eq 'off') { $env:LARP_HEAP_FIRST_LANE = '0' }
if ($opt['audio_gain'] -ne 'default') { $env:LARP_DSP_GAIN = $opt['audio_gain'] }
if ($opt['audio_reverb'] -eq 'off') { $env:LARP_DSP_CONVOLVE = '0' }
if ($opt['byte_views'] -eq 'off') { $env:LARP_BYTE_VIEWS = '0' }
if ($opt['virtual_hud'] -eq 'on') { $env:LARP_EXPERIMENTAL_VIRTUAL_HUD = '1' }
if ($opt['upscaler_scale'] -ne 'default') { $env:LARP_UPSCALER_SCALE = $opt['upscaler_scale'] }
if ($opt['card_times'] -eq 'on') { $env:LARP_CARD_TIMES = '1' }
if ($opt['anisotropy'] -ne 'default') { $env:LARP_ANISOTROPY = $opt['anisotropy'] }
if ($opt['defer_lists'] -eq 'on') { $env:LARP_DEFER_LISTS = '1' } elseif ($opt['defer_lists'] -eq 'auto') { $env:LARP_DEFER_LISTS = 'auto' }
if ($opt['coalesce_sends'] -eq 'off') { $env:LARP_COALESCE_SENDS = '0' }
if ($opt['skip_untouched_lists'] -eq 'off') { $env:LARP_OPT_SKIP_UNTOUCHED_LISTS = '0' }
if ($opt['copies_on_graphics'] -eq 'off') { $env:LARP_COPIES_ON_GRAPHICS = '0' }
if ($opt['xefg_queue'] -eq 'graphics') { $env:LARP_XEFG_QUEUE = 'graphics' }
if ($opt['keep_compression'] -eq 'off') { $env:LARP_KEEP_SHADER_RESOURCE = '0' }
if ($opt['scoped_twin_barriers'] -eq 'off') { $env:LARP_SCOPED_TWIN_BARRIERS = '0' }
if ($opt['direct_constants'] -eq 'off') { $env:LARP_DIRECT_CONSTANTS = '0' }
if ($opt['rt_fast_trace'] -eq 'off') { $env:LARP_RT_FAST_TRACE = '0' }
if ($opt['window_cull_order'] -eq 'off') { $env:LARP_WINDOW_CULL_ORDER = '0' }
if ($opt['exp_copy_pool'] -eq 'off') { $env:LARP_EXP_COPY_POOL = '0' }
if ($opt['fast_legacy_mul'] -eq 'on') { $env:LARP_FAST_LEGACY_MUL = '1' }
if ($opt['amd_wave32_cs'] -eq 'off') { $env:LARP_AMD_WAVE32_CS = '0' }
if ($opt['kills_go_on'] -eq 'off') { $env:LARP_KILLS_GO_ON = '0' }
if ($opt['hdr'] -eq 'on') { $env:LARP_HDR = '1' }
if ($opt['hdr_paper_white'] -ne 'default') { $env:LARP_HDR_PAPER_WHITE = $opt['hdr_paper_white'] }
if ($opt['join_wake'] -eq 'off') { $env:LARP_JOIN_WAKE = '0' } elseif ($opt['join_wake'] -eq 'report') { $env:LARP_JOIN_WAKE = 'report' }
if ($opt['job_futex'] -eq 'off') { $env:LARP_JOB_FUTEX = '0' }
$shaderOpt = 767 + $(if ($opt['opt_hoist'] -eq 'on') { 1024 } else { 0 }) + $(if ($opt['opt_guarded'] -eq 'on') { 4096 } else { 0 })
if ($shaderOpt -ne 767) { $env:LARP_SHADER_OPT = "$shaderOpt" }
if ($opt['native_half_ops'] -eq 'on') { $env:LARP_NATIVE_HALF_OPS = '1' }
if ($opt['lighting_first'] -eq 'off') { $env:LARP_LIGHTING_FIRST = '0' }
if ($opt['heap_ahead'] -eq 'off') { $env:LARP_HEAP_AHEAD = '0' }
if ($opt['mips_batch'] -eq 'off') { $env:LARP_MIPS_BATCH = '0' }
if ($opt['tex_ahead'] -eq 'off') { $env:LARP_TEX_AHEAD = '0' }
if ($opt['apu_ahead'] -eq 'off') { $env:LARP_APU_AHEAD = '0' }
if ($opt['dsp_fft'] -eq 'off') { $env:LARP_DSP_FFT = '0' }
# No replacement shaders: an empty folder of them (LARP_SHADER_REPLACE names a folder; '0' was read as one and larp quit).
if ($opt['shader_replace'] -eq 'off') { $none = Join-Path $bin 'shader-replace-none'; New-Item -ItemType Directory -Force $none | Out-Null; $env:LARP_SHADER_REPLACE = $none }

$logs = Join-Path $here 'logs'
New-Item -ItemType Directory -Force $env:LARP_CACHE_DIR, $env:LARP_DATA_DIR, $logs | Out-Null
$log = Join-Path $logs 'play.log'

# perso (test 24): play.log and system.log are written anew below. Those of the launch before are kept first, together, as
# logs\play-<date and time it ended>.log: system.log's lines (that session's options), then the log. Nothing is deleted,
# and a copy that cannot be made never stops the game from starting.
try {
    $last = Get-Item -LiteralPath $log -ErrorAction Stop
    $kept = Join-Path $logs ('play-{0:yyyy-MM-dd_HH-mm-ss}.log' -f $last.LastWriteTime)
    if ($last.Length -gt 0 -and -not (Test-Path -LiteralPath $kept)) {
        $to = [IO.File]::Create("$kept.part")
        try {
            foreach ($part in (Join-Path $logs 'system.log'), $log, "$log.err") {
                if (-not (Test-Path -LiteralPath $part)) { continue }
                $from = [IO.File]::Open($part, 'Open', 'Read', 'ReadWrite')
                try { $from.CopyTo($to) } finally { $from.Dispose() }
            }
        } finally { $to.Dispose() }
        Move-Item -LiteralPath "$kept.part" -Destination $kept
    }
} catch { }

# logs\system.log: the hardware and Windows of this PC, for bug reports (no user or machine names).
try {
    $gpu = Get-CimInstance Win32_VideoController | Where-Object { $_.Name -notmatch 'Basic|Virtual|Remote' }
    $cpu = (Get-CimInstance Win32_Processor | Select-Object -First 1).Name
    $os = Get-CimInstance Win32_OperatingSystem
    $sys = @(
        "graphics: " + (($gpu | ForEach-Object { "$($_.Name) (driver $($_.DriverVersion))" }) -join '; ')
        "cpu:      $cpu"
        ("ram:      {0:N1} GB, commit limit (RAM + page file) {1:N1} GB" -f ($os.TotalVisibleMemorySize / 1MB), ($os.TotalVirtualMemorySize / 1MB))
        "windows:  $($os.Caption) $($os.Version) (build $($os.BuildNumber))"
        "console:  Xbox Series $(if ($SeriesS) { 'S' } else { 'X' })"
        "options:  " + (($opt.Keys | Sort-Object | ForEach-Object { "$_=$($opt[$_])" }) -join ' ')
    )
    Set-Content -Path (Join-Path $logs 'system.log') -Value $sys -Encoding utf8
} catch { }
# Series S: the game's global illumination is "low" there, whose bounce lighting flickers in dark patches
# (larp-amd issue 414; MrEikka/jaxe's testers too); "medium" does not and costs about 1 fps. Put in once
# when settings.ini names none: a value picked in F10 or the launcher stays.
if ($SeriesS) {
    try {
        $gameSettings = Join-Path (Join-Path (Join-Path $here 'data') '7952987A') 'settings.ini'
        $text = if (Test-Path $gameSettings) { [IO.File]::ReadAllText($gameSettings) } else { "[picture]`r`n" }
        if ($text -notmatch '(?m)^\s*global_illumination_quality\s*=') {
            New-Item -ItemType Directory -Force (Split-Path -Parent $gameSettings) | Out-Null
            $text = $text.TrimEnd() + "`r`nglobal_illumination_quality = medium`r`n"
            [IO.File]::WriteAllText($gameSettings, $text, (New-Object System.Text.UTF8Encoding($false)))
        }
    } catch { }
}
Set-Location $here
$args_ = @('run', "`"$title`"", '--execute')
if ($SeriesS) { $args_ += @('--console', 'series-s') }
if ($opt['stream_budget'] -ne 'default') { $args_ += @('--stream-budget', $opt['stream_budget']) }
$args_ += '--'
if (-not $Intro) { $args_ += '-skipToIIS' }
Write-Host "game: $title, as an Xbox Series $(if ($SeriesS) { 'S' } else { 'X' })"
Write-Host "options.ini: frame rate $($opt['frame_rate']) (default: the game's settings, F10 or the launcher), stream budget $($opt['stream_budget'])"
Write-Host "log:  $log"
$p = Start-Process -FilePath (Join-Path $bin 'larp.exe') -ArgumentList $args_ -NoNewWindow -PassThru `
    -RedirectStandardOutput $log -RedirectStandardError "$log.err"
$null = $p.Handle
$p.WaitForExit()
Get-Content "$log.err" | Add-Content $log
Remove-Item -LiteralPath "$log.err"
Write-Host "exit $($p.ExitCode)"
exit $p.ExitCode

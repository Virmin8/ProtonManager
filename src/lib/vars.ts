import type { SystemInfo } from "./api";
// What launch settings (environment variables) do. Which build understands which one comes from
// scanning the build's own scripts (BuildInfo.options); this file only explains them.

export type Category =
  | "Graphics"
  | "Upscaling"
  | "Display & HDR"
  | "Performance"
  | "GPU & NVIDIA"
  | "Controllers"
  | "Audio & video"
  | "Overlays & HUD"
  | "Compatibility"
  | "Logging";

export const CATEGORIES: Category[] = [
  "Graphics",
  "Upscaling",
  "Display & HDR",
  "Performance",
  "GPU & NVIDIA",
  "Controllers",
  "Audio & video",
  "Overlays & HUD",
  "Compatibility",
  "Logging",
];

export interface VarInfo {
  cat: Category;
  /** What it does, in a sentence or two. */
  d: string;
  /** What to set it to ("1" for a switch). */
  v?: string;
  /** Read by DXVK, VKD3D, Mesa, Wine or a layer, so it works with any build. */
  any?: boolean;
}

const on = "1";

export const VARS: Record<string, VarInfo> = {
  // Graphics
  PROTON_USE_WINED3D: { cat: "Graphics", v: on, d: "Use Wine's OpenGL renderer (WineD3D) instead of DXVK for DirectX 9–11. Slower, but can fix games that glitch or crash with DXVK." },
  PROTON_USE_WINED3D11: { cat: "Graphics", v: on, d: "Same as PROTON_USE_WINED3D, but only for DirectX 10 and 11." },
  PROTON_NO_D3D11: { cat: "Graphics", v: on, d: "Hide DirectX 11, so games that support it fall back to an older version." },
  PROTON_NO_D3D10: { cat: "Graphics", v: on, d: "Hide DirectX 10." },
  PROTON_DXVK_D3D8: { cat: "Graphics", v: on, d: "Run DirectX 8 through DXVK (D8VK). Now the default; kept for older setups." },
  PROTON_NO_D8VK: { cat: "Graphics", v: on, d: "Run DirectX 8 through Wine's renderer instead of DXVK." },
  PROTON_NO_D7VK: { cat: "Graphics", v: on, d: "Run DirectX 7 and older through Wine's renderer instead of D7VK." },
  PROTON_D7VK_DDRAW: { cat: "Graphics", v: on, d: "Use D7VK for DirectDraw games too (very old 2D games)." },
  PROTON_DXVK_SAREK: { cat: "Graphics", v: on, d: "Use the DXVK-Sarek fork, which keeps DirectX 9–11 working on older GPUs without Vulkan 1.3." },
  VKD3D_FEATURE_LEVEL: { cat: "Graphics", v: "12_1", d: "DirectX 12 feature level VKD3D reports to the game, e.g. 12_0 or 12_2. Some games do not start unless it is high enough." },
  PROTON_OLD_GL_STRING: { cat: "Graphics", v: on, d: "Report a shorter OpenGL extension list. Fixes old OpenGL games that crash on long lists." },
  FNA3D_FORCE_DRIVER: { cat: "Graphics", v: "D3D11", d: "Renderer for FNA (XNA) games, e.g. D3D11 or Vulkan." },
  PYROVEIL: { cat: "Graphics", v: on, d: "Load the Pyroveil Vulkan layer, which rewrites shaders for games that hit driver bugs. Pair with PYROVEIL_CONFIG." },
  ENABLE_VKBASALT: { cat: "Graphics", v: on, d: "Load vkBasalt for post-processing effects (sharpening, SMAA, ReShade shaders)." },
  VKD3D_CONFIG: { cat: "Graphics", any: true, v: "dxr", d: "VKD3D-Proton (DirectX 12) options, comma-separated: dxr turns on ray tracing, no_upload_hvv can help stutter." },
  DXVK_FILTER_DEVICE_NAME: { cat: "GPU & NVIDIA", any: true, v: "RX 7800", d: "Only show DXVK GPUs whose name contains this. Picks the right GPU on dual-GPU systems." },
  DXVK_FILTER_DEVICE_UUID: { cat: "GPU & NVIDIA", v: "uuid", d: "Only show DXVK the GPU with this UUID." },
  DXVK_FRAME_RATE: { cat: "Performance", any: true, v: "60", d: "Cap the frame rate inside DXVK (DirectX 9–11)." },
  PROTON_FRAME_RATE: { cat: "Performance", v: "60", d: "Cap the frame rate for both DirectX 9–11 (DXVK) and DirectX 12 (VKD3D) in one setting." },
  MESA_SHADER_CACHE_MAX_SIZE: { cat: "Performance", any: true, v: "12G", d: "Size limit of Mesa's shared shader cache (AMD and Intel), e.g. 12G. Games outside Steam share one cache, 1 GB by default: past it the oldest shaders are deleted, so a big game pushes out another's. Through Proton this also reaches SCSKiller's compiles." },
  VKD3D_FRAME_RATE:{ cat: "Performance", any: true, v: "60", d: "Cap the frame rate inside VKD3D-Proton (DirectX 12)." },
  WINEDLLOVERRIDES: { cat: "Compatibility", any: true, v: "dxgi=n,b", d: "Choose native (n, the game's own) or built-in (b, Wine's) DLLs, e.g. for mod loaders like ReShade or OptiScaler: dxgi=n,b." },

  // Upscaling
  PROTON_UPSCALER_UPGRADE: { cat: "Upscaling", v: on, d: "Wineland: swap the game's FSR, DLSS and XeSS for the newest versions the GPU supports, downloading them once." },
  PROTON_UPSCALER_INFO: { cat: "Upscaling", v: on, d: "Wineland: show which upscaler and version the game is really using." },
  WINE_FSR4_LITE: { cat: "Upscaling", v: on, d: "Wineland: use FSR 4's lighter model. Picked automatically on integrated GPUs; 0 forces the full one." },
  WINE_FSR4_PROVIDER: { cat: "Upscaling", v: "folder", d: "Wineland: take the FSR 4 DLL from this folder instead of downloading it." },
  WINE_FFX_PROVIDER: { cat: "Upscaling", v: "folder", d: "Wineland: take the FidelityFX DLLs from this folder instead of downloading them." },
  WINE_DLSS_PROVIDER: { cat: "Upscaling", v: "folder", d: "Wineland: take the DLSS DLLs from this folder instead of downloading them." },
  WINE_XESS_PROVIDER: { cat: "Upscaling", v: "folder", d: "Wineland: take the XeSS DLLs from this folder instead of downloading them." },
  WINE_OPTISCALER_NAME: { cat: "Upscaling", v: "dxgi.dll", d: "Wineland: load OptiScaler under this DLL name, so any upscaler the game has can be swapped for another." },
  PROTON_FSR4_UPGRADE: { cat: "Upscaling", v: on, d: "Replace the game's FSR 3.1 with FSR 4 (AMD RDNA 4, or RDNA 3 with the emulated path). Set a version number instead of 1 to pin that version." },
  PROTON_FSR3_UPGRADE: { cat: "Upscaling", v: on, d: "Upgrade the game's FSR 3 DLLs to the newest FSR 3.1." },
  PROTON_FFX3_UPGRADE: { cat: "Upscaling", v: on, d: "Upgrade the game's FidelityFX SDK 3 DLLs. Set a version number instead of 1 to pin that version." },
  PROTON_FFX4_UPGRADE: { cat: "Upscaling", v: on, d: "Upgrade the game's FidelityFX SDK DLLs to version 4. Set a version number instead of 1 to pin that version." },
  PROTON_MLFG_UPGRADE: { cat: "Upscaling", v: on, d: "Use AMD's machine-learning frame generation where the game uses FSR frame generation." },
  PROTON_DLSS_UPGRADE: { cat: "Upscaling", v: on, d: "Upgrade the game's DLSS to the newest version (NVIDIA). Set a version number instead of 1 to pin that version." },
  PROTON_XESS_UPGRADE: { cat: "Upscaling", v: on, d: "Upgrade the game's XeSS to the newest version. Set a version number instead of 1 to pin that version." },
  PROTON_STREAMLINE_UPGRADE: { cat: "Upscaling", v: on, d: "Upgrade NVIDIA Streamline, which DLSS frame generation and Reflex run through. Set a version number instead of 1 to pin that version." },
  PROTON_USE_OPTISCALER: { cat: "Upscaling", v: on, d: "Install OptiScaler into the game so that DLSS, FSR and XeSS can be swapped for each other. Set a version number instead of 1 to pin that version." },
  PROTON_FSR4_INDICATOR: { cat: "Upscaling", v: on, d: "Show AMD's on-screen FSR 4 indicator, to confirm that it is active." },
  PROTON_DLSS_INDICATOR: { cat: "Upscaling", v: on, d: "Show NVIDIA's on-screen DLSS indicator." },
  PROTON_OPTISCALER_NAME: { cat: "Upscaling", v: "dxgi.dll", d: "With PROTON_USE_OPTISCALER: the DLL name OptiScaler is installed as (dxgi.dll unless set). Change it if the game already uses that name." },
  PROTON_OPTISCALER_CONFIG: { cat: "Upscaling", v: "Section.Key=value", d: "With PROTON_USE_OPTISCALER: settings written into OptiScaler's config file." },
  PROTONFIXES_DISABLE_UPSCALERS: { cat: "Upscaling", v: on, d: "Turn off all the upscaler upgrades (FSR, DLSS, XeSS, OptiScaler) for this game." },
  PROTON_ENABLE_NGX_UPDATER:{ cat: "Upscaling", v: on, d: "Let NVIDIA's NGX updater pull newer DLSS models and turn on its DLSS overrides." },

  // Display & HDR
  PROTON_ENABLE_WAYLAND: { cat: "Display & HDR", v: on, d: "Run the game as a native Wayland window instead of through XWayland. Needed for HDR outside gamescope; Steam Input and the overlay may not work." },
  PROTON_USE_WAYLAND: { cat: "Display & HDR", v: on, d: "Another name for PROTON_ENABLE_WAYLAND." },
  PROTON_WAYLAND_MONITOR: { cat: "Display & HDR", v: "DP-1", d: "With Wayland on, the monitor the game treats as primary (a connector name like DP-1)." },
  WAYLANDDRV_PRIMARY_MONITOR: { cat: "Display & HDR", v: "DP-1", d: "Wine's own setting for the Wayland primary monitor. If unset, the build takes it from the desktop settings." },
  PROTON_ENABLE_HDR: { cat: "Display & HDR", v: on, d: "Turn on HDR. Needs Wayland (or gamescope) and an HDR-capable display." },
  PROTON_USE_HDR: { cat: "Display & HDR", v: on, d: "Another name for PROTON_ENABLE_HDR." },
  PROTON_FORCE_HDR: { cat: "Display & HDR", v: on, d: "Report HDR to the game even if the display check fails." },
  DXVK_HDR: { cat: "Display & HDR", any: true, v: on, d: "Let DXVK expose HDR to DirectX 9–11 games." },
  DISABLE_WINE_HDR_COLORSPACE_LAYER: { cat: "Display & HDR", v: on, d: "Don't load the Vulkan layer that passes HDR colour information to Wayland." },
  PROTON_LIMIT_RESOLUTIONS: { cat: "Display & HDR", v: "32", d: "Only list this many screen resolutions. Some games crash with long lists; the build sets it for a few known ones." },
  PROTON_NO_WM_DECORATION: { cat: "Display & HDR", v: on, d: "Hide window borders and title bars. Fixes some borderless-windowed games." },
  WINE_DISABLE_GAMESCOPE_MAX_SIZE_HACK: { cat: "Display & HDR", v: on, d: "Turn off Wine's window-size workaround for gamescope." },
  WINE_IGNORE_STARTUP_SHOW_WINDOW: { cat: "Display & HDR", v: on, d: "Ignore how the game asks its first window to appear (minimised, hidden). Fixes games that start invisible." },
  PROTON_NO_XIM: { cat: "Display & HDR", v: on, d: "Don't use the X input method. Fixes stuck keys and missing text input in some games." },

  // Performance
  PROTON_NO_ESYNC: { cat: "Performance", v: on, d: "Turn off esync (eventfd synchronisation). Only needed if a game misbehaves with it." },
  PROTON_NO_FSYNC: { cat: "Performance", v: on, d: "Turn off fsync (futex synchronisation). Only needed if a game misbehaves with it." },
  PROTON_NO_NTSYNC: { cat: "Performance", v: on, d: "Turn off NTSYNC, the kernel's Windows-style synchronisation, and fall back to fsync or esync." },
  PROTON_USE_WOW64: { cat: "Performance", v: on, d: "Run 32-bit games through Wine's new WoW64 mode, with no 32-bit Linux libraries." },
  PROTON_LOCAL_SHADER_CACHE: { cat: "Performance", v: on, d: "Keep shader caches inside the game's prefix. Mostly for non-Steam games, so their caches survive." },
  PROTON_CPU_TOPOLOGY: { cat: "Performance", v: "4:0,1,2,3", d: "Pretend the CPU has this many cores (count:core list). Fixes games that crash or stutter with many cores." },
  WINE_CPU_TOPOLOGY: { cat: "Performance", v: "4:0,1,2,3", d: "Wine's own form of PROTON_CPU_TOPOLOGY." },
  PROTON_HEAP_DELAY_FREE: { cat: "Performance", v: on, d: "Delay freeing memory. Works around crashes in games that use memory after freeing it." },
  PROTON_HEAP_ZERO_MEMORY: { cat: "Performance", v: on, d: "Clear new memory before handing it to the game. Fixes some random crashes." },
  PROTON_DXVK_LOWLATENCY: { cat: "Performance", v: on, d: "Use DXVK's low-latency frame pacing (DirectX 9–11)." },
  PROTON_VKD3D_LOWLATENCY: { cat: "Performance", v: on, d: "Use VKD3D's low-latency frame pacing (DirectX 12)." },
  LOW_LATENCY_LAYER: { cat: "Performance", v: on, d: "Load a Vulkan layer that offers Reflex-style low latency on AMD and Intel GPUs." },
  DXVK_NVAPI_VKREFLEX: { cat: "Performance", v: on, d: "Turn on NVIDIA Reflex through Vulkan for games that support Reflex." },
  WINE_DISABLE_HARDWARE_SCHEDULING: { cat: "Performance", v: on, d: "Tell games GPU hardware scheduling is off. Some games crash when it is reported as enabled." },

  // GPU & NVIDIA
  PROTON_HIDE_NVIDIA_GPU: { cat: "GPU & NVIDIA", v: on, d: "Make an NVIDIA GPU look like an AMD one. For games that break on NVIDIA-only paths." },
  PROTON_HIDE_INTEL_GPU: { cat: "GPU & NVIDIA", v: on, d: "Make an Intel GPU look like an AMD one." },
  PROTON_HIDE_VANGOGH_GPU: { cat: "GPU & NVIDIA", v: on, d: "Hide the Steam Deck's GPU identity from the game." },
  PROTON_HIDE_APU: { cat: "GPU & NVIDIA", v: on, d: "Report an AMD integrated GPU as a regular GPU. For games that refuse to run on APUs." },
  WINE_HIDE_AMD_GPU: { cat: "GPU & NVIDIA", v: on, d: "Make an AMD GPU look like an NVIDIA one. The build sets it for a few games." },
  WINE_HIDE_AMD_CPU: { cat: "GPU & NVIDIA", v: on, d: "Make an AMD CPU look like an Intel one. The build sets it for a few games." },
  PROTON_RADV: { cat: "GPU & NVIDIA", v: on, d: "Wineland: use its own bundled, newer Mesa RADV Vulkan driver for AMD instead of the system one." },
  PROTON_DISABLE_NVAPI: { cat: "GPU & NVIDIA", v: on, d: "Turn off NVAPI (NVIDIA's API). Fixes some games on NVIDIA; loses DLSS and Reflex." },
  PROTON_FORCE_NVAPI: { cat: "GPU & NVIDIA", v: on, d: "Turn NVAPI on even where the build would leave it off, e.g. for DLSS in a game on its no-NVAPI list." },
  PROTON_ENABLE_NVAPI: { cat: "GPU & NVIDIA", v: on, d: "Older name for turning NVAPI on. Newer builds have it on by default for NVIDIA." },
  PROTON_NVIDIA_LIBS: { cat: "GPU & NVIDIA", v: on, d: "Bring in NVIDIA's own libraries (CUDA, NVENC, NVML, OptiX) for games and tools that need them." },
  PROTON_NVIDIA_LIBS_NO_32BIT: { cat: "GPU & NVIDIA", v: on, d: "Like PROTON_NVIDIA_LIBS, without the 32-bit ones." },
  PROTON_NVIDIA_NVCUDA: { cat: "GPU & NVIDIA", v: on, d: "Make CUDA available to the game (PhysX and some tools)." },
  PROTON_NVIDIA_NVENC: { cat: "GPU & NVIDIA", v: on, d: "Make NVIDIA's video encoder available (in-game recording or streaming)." },
  PROTON_NVIDIA_NVML: { cat: "GPU & NVIDIA", v: on, d: "Make NVML available, so games can read GPU stats." },
  PROTON_NVIDIA_NVOPTIX: { cat: "GPU & NVIDIA", v: on, d: "Make OptiX available (ray-traced denoising in some games and tools)." },
  PROTON_ZLUDA: { cat: "GPU & NVIDIA", v: on, d: "Run CUDA software on AMD GPUs through ZLUDA." },
  PROTON_NATIVE_AGS: { cat: "GPU & NVIDIA", v: on, d: "Use AMD's own AGS library instead of Proton's replacement." },

  // Controllers
  PROTON_NO_STEAMINPUT: { cat: "Controllers", v: on, d: "Disable Steam Input so that the game reads the controller directly. On by default with Wayland." },
  PROTON_PREFER_SDL: { cat: "Controllers", v: on, d: "Read controllers through SDL instead of HID. Fixes controllers that are not detected or are mapped incorrectly." },
  PROTON_USE_SDL: { cat: "Controllers", v: on, d: "Another name for PROTON_PREFER_SDL." },
  PROTON_EMULATE_STEAMINPUT: { cat: "Controllers", v: on, d: "Keep Steam's virtual controller visible even when Steam Input is off." },
  PROTON_SPOOF_STEAMINPUT_VIDPID: { cat: "Controllers", v: on, d: "Report Steam's virtual controller as an Xbox 360 pad. The build sets it for a few games." },
  PROTON_STEAMINPUT_FALLBACK: { cat: "Controllers", v: on, d: "Fall back to Steam Input's XInput controller, with HID access so Sony pads keep working." },
  PROTON_STEAMINPUT_XINPUT_FALLBACK: { cat: "Controllers", v: on, d: "Another name for PROTON_STEAMINPUT_FALLBACK." },
  PROTON_USE_XALIA: { cat: "Controllers", v: "0", d: "Xalia allows game launchers to be controlled with a controller. On for supported games; 0 turns it off, 1 tries it everywhere." },
  PROTON_ENABLE_WINEBTH: { cat: "Controllers", v: on, d: "Turn on Wine's Bluetooth support, for games that talk to Bluetooth devices themselves." },

  // Audio & video
  PROTON_USE_PIPEWIRE: { cat: "Audio & video", v: on, d: "Send audio straight to PipeWire instead of through PulseAudio. Can lower latency and fix crackling." },
  PROTON_ENABLE_PIPEWIRE: { cat: "Audio & video", v: on, d: "Another name for PROTON_USE_PIPEWIRE." },
  PROTON_SPATIAL_SOUND: { cat: "Audio & video", v: on, d: "Turn on Windows spatial sound for games that support it." },
  PROTON_ENABLE_MEDIACONV: { cat: "Audio & video", v: on, d: "Turn on media conversion, so in-game videos in formats Wine cannot decode still play." },
  PROTON_MEDIACONV_NO_VIDEO: { cat: "Audio & video", v: on, d: "Play a blank video instead of converting it. The build sets it for a few games whose videos hang." },
  PROTON_MIDI_SOUNDFONT: { cat: "Audio & video", v: "path.sf2", d: "Soundfont for the built-in MIDI synth, for older games with MIDI music." },
  PROTON_NO_MIDI_SYNTH: { cat: "Audio & video", v: on, d: "Turn off the built-in MIDI synth." },

  // Overlays & HUD
  PROTON_HUD: { cat: "Overlays & HUD", v: "3", d: "Wineland: DXVK's on-screen stats, as a preset from 1 (FPS only) to 5 (everything). Additional items can be added after a comma." },
  DXVK_HUD: { cat: "Overlays & HUD", any: true, v: "fps", d: "DXVK's on-screen display: fps, frametimes, gpuload, devinfo and more, comma-separated." },
  MANGOHUD: { cat: "Overlays & HUD", any: true, v: on, d: "Show the MangoHud overlay (FPS, frame times, temperatures). Needs MangoHud installed." },
  PROTON_WAYLAND_STEAM_OVERLAY: { cat: "Overlays & HUD", v: "0", d: "Wineland: brings Steam's overlay to Vulkan and DirectX games on Wayland. On whenever Steam's overlay is available; 0 turns it off." },
  PROTON_WAYLAND_OPENGL_OVERLAY: { cat: "Overlays & HUD", v: on, d: "Wineland: keep Steam's overlay working for OpenGL games on Wayland. Per game, because the build cannot detect the API itself." },
  DISABLE_WINE_WAYLAND_STEAM_OVERLAY_LAYER: { cat: "Overlays & HUD", v: on, d: "Don't load the Vulkan layer that brings the Steam overlay to Wayland." },

  // Compatibility
  PROTON_FORCE_LARGE_ADDRESS_AWARE: { cat: "Compatibility", v: on, d: "Let 32-bit games use up to 4 GB of memory. Fixes out-of-memory crashes, especially when modded." },
  PROTON_LIMIT_ADDRESS_SPACE: { cat: "Compatibility", v: on, d: "Limit the memory addresses the game sees. For a few games that crash with large address spaces." },
  PROTON_USE_WRITECOPY: { cat: "Compatibility", v: on, d: "Simulate Windows copy-on-write memory. Some anti-cheat and DRM need it." },
  PROTON_SET_GAME_DRIVE: { cat: "Compatibility", v: on, d: "Give the game's folder its own drive letter (S:). Fixes games that cannot handle long paths." },
  PROTON_SET_STEAM_DRIVE: { cat: "Compatibility", v: on, d: "Give the Steam folder its own drive letter." },
  PROTON_NATIVE_STEAM: { cat: "Compatibility", v: on, d: "Turn off Proton's bridge to the Linux Steam client. For games that bring their own Steam client or run outside Steam." },
  PROTON_USE_ARM64: { cat: "Compatibility", v: "0", d: "On ARM computers, 0 runs games through x86 emulation instead of Wine's ARM64 build." },
  PROTONFIXES_DISABLE: { cat: "Compatibility", v: on, d: "Skip protonfixes, the build's automatic per-game fixes. Try it if a fix is making a game worse." },
  COPYPREFIX:{ cat: "Compatibility", v: on, d: "Steam Deck feature: copy the game's prefix and shader cache to the drive the game is installed on." },

  // Logging
  PROTON_LOG: { cat: "Logging", v: on, d: "Write a log to ~/steam-<appid>.log. Turns on extra logging defaults too. Slows games down, so switch it off after." },
  PROTON_LOG_DIR: { cat: "Logging", v: "path", d: "Folder for PROTON_LOG's log file." },
  PROTON_CRASH_REPORT_DIR: { cat: "Logging", v: "path", d: "Folder to save crash reports in." },
  WINEDEBUG: { cat: "Logging", any: true, v: "-all", d: "Wine debug channels. -all turns logging off; +loaddll shows which DLLs load." },
  DXVK_LOG_LEVEL: { cat: "Logging", any: true, v: "none", d: "How much DXVK logs: none, error, warn, info, debug." },
  VKD3D_DEBUG: { cat: "Logging", any: true, v: "none", d: "How much VKD3D-Proton logs." },
};

/** Variables worth listing for every build even though its scripts don't read them. */
export const ANY_BUILD = Object.entries(VARS).filter(([, v]) => v.any).map(([k]) => k);

export function info(k: string): VarInfo | undefined {
  return VARS[k];
}

/** Category for a variable we have no description for. */
export function guessCat(k: string): Category {
  if (/LOG|DEBUG|TRACE/.test(k)) return "Logging";
  if (/HDR|WAYLAND|MONITOR|RESOLUTION/.test(k)) return "Display & HDR";
  if (/NVIDIA|NVAPI|GPU|AMD/.test(k)) return "GPU & NVIDIA";
  if (/FSR|DLSS|XESS|UPSCAL|FFX/.test(k)) return "Upscaling";
  if (/INPUT|SDL|XALIA|SONY|CONTROLLER/.test(k)) return "Controllers";
  if (/AUDIO|PIPEWIRE|MIDI|SOUND|MEDIA/.test(k)) return "Audio & video";
  if (/HUD|OVERLAY/.test(k)) return "Overlays & HUD";
  if (/D3D|DXVK|VKD3D|WINED3D|VK/.test(k)) return "Graphics";
  return "Compatibility";
}

/**
 * Options worth trying on this PC, with why. Only per-game suggestions: none of them is turned on
 * for you, and every one is easy to take off again.
 */
export function recommended(sys: SystemInfo | undefined, hasHeroicGames: boolean): Map<string, string> {
  const m = new Map<string, string>();
  if (!sys) return m;
  const amd = sys.gpus.includes("amd");
  const nvidia = sys.gpus.includes("nvidia");
  const intel = sys.gpus.includes("intel");
  m.set("PROTON_UPSCALER_UPGRADE", "Keeps every game's FSR, DLSS or XeSS on the newest version the GPU supports, with no per-game configuration.");
  if (amd) {
    m.set("PROTON_FSR4_UPGRADE", "AMD GPU detected. On RX 9000 series cards, FSR 4 is considerably sharper than the FSR 3.1 included with games, at similar performance. Use it with games that support FSR 3.1.");
    m.set("PROTON_USE_OPTISCALER", "For games that only offer DLSS: OptiScaler allows an AMD GPU to use FSR 4 instead.");
  }
  if (intel && !amd) m.set("PROTON_USE_OPTISCALER", "For games that only offer DLSS: OptiScaler allows an Intel GPU to use XeSS instead.");
  if (nvidia) {
    m.set("PROTON_DLSS_UPGRADE", "NVIDIA GPU detected. Newer DLSS versions offer noticeably better image quality than the versions most games include.");
    m.set("DXVK_NVAPI_VKREFLEX", "NVIDIA GPU detected. Reflex reduces input latency in supported games, mainly shooters.");
  }
  if (sys.wayland)
    m.set("PROTON_ENABLE_WAYLAND", "Wayland session detected. A native Wayland window can be smoother and is required for HDR. Enable it per game, and disable it if Steam Input or the Steam overlay stops working.");
  if (hasHeroicGames)
    m.set("PROTON_LOCAL_SHADER_CACHE", "Heroic games detected. Without this option their shader caches are not kept, so they stutter again after updates.");
  return m;
}

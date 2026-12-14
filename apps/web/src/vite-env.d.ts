/// <reference types="vite/client" />

interface ImportMetaEnv {
    // Set automatically by the Tauri CLI during tauri dev / tauri build.
  // Undefined in plain web builds — used to detect the desktop context.
  readonly TAURI_PLATFORM?: string
  // Release version injected by vite.config.ts ("0.0.0-dev" outside a release build).
  readonly VITE_HUXFLUX_VERSION?: string
}

interface ImportMeta {
  readonly env: ImportMetaEnv
}

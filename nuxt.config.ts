// Nuxt en SPA servie par Tauri : pas de SSR, rien de chargé depuis le réseau à l'exécution.
const uiIcons = [
  'arrow-down', 'arrow-left', 'arrow-right', 'arrow-up', 'check', 'chevron-down', 'chevron-left',
  'chevron-right', 'chevron-up', 'circle-alert', 'circle-check', 'circle-x', 'info', 'loader-circle',
  'minus', 'monitor', 'moon', 'search', 'sun', 'triangle-alert', 'x',
  // Choisies à l'exécution (type de pièce jointe) : invisibles pour le scan.
  'file', 'file-image', 'file-video', 'file-audio', 'file-text', 'file-archive', 'file-spreadsheet', 'mail',
].map(name => `lucide:${name}`)

export default defineNuxtConfig({
  modules: ['@nuxt/eslint', '@nuxt/ui', '@pinia/nuxt', '@vueuse/nuxt'],
  ssr: false,
  devtools: { enabled: false },
  css: ['~/assets/css/main.css'],

  // Préférence de thème lue avant le premier rendu : pas de flash au lancement.
  colorMode: { preference: 'system', fallback: 'light', storageKey: 'thoda-color-mode' },

  ui: {
    theme: { colors: ['primary', 'neutral', 'warning', 'error'] },
  },

  compatibilityDate: '2026-12-01',

  vite: {
    clearScreen: false,
    envPrefix: ['VITE_', 'TAURI_'],
    server: {
      strictPort: true,
      watch: { ignored: ['**/src-tauri/**', '**/crates/**', '**/target/**'] },
    },
  },
  telemetry: false,

  eslint: {
    config: { stylistic: true },
  },

  // Polices téléchargées au build et servies localement.
  fonts: {
    families: [
      { name: 'Inter', provider: 'google', weights: [400, 500, 600, 700] },
      { name: 'JetBrains Mono', provider: 'google', weights: [400] },
    ],
  },

  // Icônes embarquées dans le bundle : aucune requête vers l'API Iconify.
  icon: {
    provider: 'none',
    fallbackToApi: false,
    clientBundle: { scan: true, icons: uiIcons },
  },
})

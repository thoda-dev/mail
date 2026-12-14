import { createI18n } from 'vue-i18n'
import type { Lang } from '~/bindings'
import en from './en'
import fr from './fr'

export type { Lang }

/** Le français a deux formes : « 0 brouillon », « 1 brouillon », « 2 brouillons ». */
function frenchPlural(choice: number, choicesLength: number): number {
  if (choicesLength === 2) return choice > 1 ? 1 : 0
  return Math.min(choice, choicesLength - 1)
}

/** Traductions de l'interface. La langue vient de Rust (préférences, sinon langue du système) ; le français par défaut, celui des tests. */
export const i18n = createI18n<[typeof fr], Lang, false>({
  legacy: false,
  locale: 'fr',
  fallbackLocale: 'fr',
  messages: { fr, en },
  pluralRules: { fr: frenchPlural },
  missingWarn: false,
  fallbackWarn: false,
})

/** Traduction hors composant (stores, composables, utilitaires). */
export const t = i18n.global.t

export function setLang(lang: Lang) {
  i18n.global.locale.value = lang
  if (typeof document !== 'undefined') document.documentElement.lang = lang
}

export function currentLang(): Lang {
  return i18n.global.locale.value
}

/** Locale des dates et des nombres : celle du système quand elle est de la même langue (`fr-CA`, `en-GB`), la langue seule sinon. */
export function intlLocale(): string {
  const lang = currentLang()
  const system = typeof navigator === 'undefined' ? [] : navigator.languages ?? [navigator.language]
  return system.find(tag => tag.toLowerCase().split('-')[0] === lang) ?? lang
}

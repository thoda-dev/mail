import { commands } from '~/bindings'
import { i18n, setLang } from '~/i18n'

/** Installe les traductions, dans la bonne langue dès le premier affichage. */
export default defineNuxtPlugin(async (nuxtApp) => {
  nuxtApp.vueApp.use(i18n)
  if (!inTauri) return
  try {
    const { language } = await commands.getPrefs()
    setLang(language === 'fr' || language === 'en' ? language : await commands.systemLanguage())
  }
  catch {
    // Le français par défaut ; le store relira les préférences.
  }
})

import { ref } from 'vue'
import { commands } from '~/bindings'
import type { OauthProvider } from '~/bindings'

const providers = ref<OauthProvider[]>([])
let asked = false

/** Connexions dans le navigateur proposées par cette version de l'appli : la liste ne change pas en cours de route. */
export function useOauthProviders() {
  if (!asked) {
    asked = true
    commands.oauthProviders().then(found => providers.value = found, () => asked = false)
  }
  return providers
}

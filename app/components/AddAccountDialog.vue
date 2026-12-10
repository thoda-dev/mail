<script setup lang="ts">
import type { Security, ServerConfig, Source } from '~/bindings'

const open = defineModel<boolean>('open', { default: false })
const toast = useToast()

const { email, password, displayName, busy, error, oauthOnly, config, source, editServers, canSubmit, submit } = useAddAccount(
  open,
  address => toast.add({ title: 'Compte ajouté', description: `${address} se synchronise.`, icon: 'i-lucide-check' }),
)

const securityItems: { label: string, value: Security }[] = [
  { label: 'TLS', value: 'tls' },
  { label: 'STARTTLS', value: 'starttls' },
  { label: 'Aucun (serveur local)', value: 'none' },
]

const sourceLabels: Record<Source, string> = {
  autoconfig: 'publiés par ton fournisseur',
  ispdb: 'base de Thunderbird',
  dns: 'annoncés dans le DNS',
  guess: 'devinés, à vérifier',
}

function describe(server: ServerConfig) {
  const security = securityItems.find(s => s.value === server.security)?.label ?? server.security
  return `${server.host}:${server.port} · ${security}`
}
</script>

<template>
  <UModal
    v-model:open="open"
    title="Ajouter un compte"
    description="Une adresse et son mot de passe : Thoda Mail trouve les réglages des serveurs."
    :ui="{ content: 'sm:max-w-lg' }"
  >
    <template #body>
      <form
        id="add-account"
        class="flex flex-col gap-4"
        @submit.prevent="submit"
      >
        <UFormField label="Adresse">
          <UInput
            v-model="email"
            type="email"
            autocomplete="email"
            placeholder="prenom@exemple.fr"
            :disabled="busy !== null"
            autofocus
            class="w-full"
          />
        </UFormField>
        <UFormField
          label="Mot de passe"
          help="Gmail, iCloud, Yahoo et Fastmail demandent un mot de passe d’application. Il reste dans le trousseau de ton système."
        >
          <UInput
            v-model="password"
            type="password"
            autocomplete="current-password"
            class="w-full"
          />
        </UFormField>
        <UFormField
          label="Ton nom"
          hint="Facultatif"
          help="Affiché à tes destinataires quand tu écris depuis ce compte."
        >
          <UInput
            v-model="displayName"
            autocomplete="name"
            class="w-full"
          />
        </UFormField>

        <UAlert
          v-if="oauthOnly"
          color="warning"
          variant="subtle"
          icon="i-lucide-lock"
          :title="`${oauthOnly} n’accepte que la connexion par son propre site`"
          description="Cette méthode (OAuth) n’est pas encore prise en charge. Elle est prévue : voir la feuille de route."
        />
        <UAlert
          v-else-if="error"
          color="error"
          variant="subtle"
          icon="i-lucide-circle-alert"
          :description="error"
        />

        <div
          v-if="config"
          class="rounded-lg border border-default p-3 text-sm"
        >
          <div class="flex items-start justify-between gap-3">
            <div class="min-w-0">
              <p class="font-medium">
                Serveurs
                <span
                  v-if="source"
                  class="font-normal text-muted"
                >· {{ sourceLabels[source] }}</span>
              </p>
              <p
                v-if="!editServers"
                class="truncate text-muted"
              >
                Réception {{ describe(config.imap) }}
              </p>
            </div>
            <UButton
              v-if="!editServers"
              label="Modifier"
              size="xs"
              color="neutral"
              variant="ghost"
              @click="editServers = true"
            />
          </div>

          <div
            v-if="editServers"
            class="mt-3 flex flex-col gap-3"
          >
            <p class="text-xs font-semibold uppercase text-muted">
              Réception (IMAP)
            </p>
            <div class="grid grid-cols-[1fr_6rem] gap-2">
              <UFormField label="Serveur">
                <UInput
                  v-model="config.imap.host"
                  class="w-full"
                />
              </UFormField>
              <UFormField label="Port">
                <UInput
                  v-model.number="config.imap.port"
                  type="number"
                  class="w-full"
                />
              </UFormField>
            </div>
            <div class="grid grid-cols-2 gap-2">
              <UFormField label="Chiffrement">
                <USelect
                  v-model="config.imap.security"
                  :items="securityItems"
                  class="w-full"
                />
              </UFormField>
              <UFormField label="Identifiant">
                <UInput
                  v-model="config.imap.username"
                  class="w-full"
                />
              </UFormField>
            </div>

            <template v-if="config.smtp">
              <p class="mt-1 text-xs font-semibold uppercase text-muted">
                Envoi (SMTP)
              </p>
              <div class="grid grid-cols-[1fr_6rem_8rem] gap-2">
                <UFormField label="Serveur">
                  <UInput
                    v-model="config.smtp.host"
                    class="w-full"
                  />
                </UFormField>
                <UFormField label="Port">
                  <UInput
                    v-model.number="config.smtp.port"
                    type="number"
                    class="w-full"
                  />
                </UFormField>
                <UFormField label="Chiffrement">
                  <USelect
                    v-model="config.smtp.security"
                    :items="securityItems"
                    class="w-full"
                  />
                </UFormField>
              </div>
            </template>
          </div>
        </div>
      </form>
    </template>

    <template #footer>
      <div class="flex w-full justify-end gap-2">
        <UButton
          label="Annuler"
          color="neutral"
          variant="ghost"
          @click="open = false"
        />
        <UButton
          type="submit"
          form="add-account"
          :label="busy === 'searching' ? 'Recherche des réglages…' : busy === 'connecting' ? 'Connexion…' : 'Ajouter'"
          :loading="busy !== null"
          :disabled="!canSubmit"
        />
      </div>
    </template>
  </UModal>
</template>

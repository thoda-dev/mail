<script setup lang="ts">
import { MAX_ATTACHMENTS, emptyDraft } from '~/stores/composer'
import type { ComposeDraft } from '~/stores/composer'

/** Zone de rédaction : sous le fil pour répondre, ou seule pour un nouveau message (champs De / À / Objet). */
const props = defineProps<{
  mode: 'reply' | 'new'
  /** Réponse : sa clé dans le store de rédaction. */
  draftKey?: string
  /** Réponse : appelé à la première saisie pour charger ses destinataires. */
  prepare?: () => Promise<void>
}>()
const emit = defineEmits<{ sent: [] }>()

const mail = useMailStore()
const composer = useComposerStore()
const toast = useToast()

/** Le brouillon appartient au store : il survit à la fermeture du drawer. */
const draft = computed(() => (props.mode === 'new' ? composer.fresh : props.draftKey === undefined ? undefined : composer.replies[props.draftKey]) ?? emptyDraft(null))

const textarea = ref<{ textareaRef?: HTMLTextAreaElement }>()
const editingRecipients = ref(props.mode === 'new')
const showCopies = ref(false)
const copies = computed(() => showCopies.value || draft.value.cc.length > 0 || draft.value.bcc.length > 0)
const error = ref<string | null>(null)

const account = computed(() => mail.accounts.find(a => a.id === draft.value.accountId))
/** « De » : le compte et l'adresse d'où le message part. */
const senderModel = computed({
  get: () => draft.value.accountId === null ? undefined : senderValue(draft.value.accountId, draft.value.from),
  set: (value: string | undefined) => {
    const chosen = value === undefined ? null : parseSenderValue(value)
    draft.value.accountId = chosen?.accountId ?? null
    draft.value.from = chosen?.from ?? null
  },
})
const senderItems = computed(() => senderOptions(mail.accounts, mail.addresses))
/** Une réponse part de son compte, mais peut choisir parmi ses adresses. */
const replySenderItems = computed(() => senderOptions(account.value ? [account.value] : [], mail.addresses))
const fromLabel = computed(() => draft.value.from ? `De ${draft.value.from}` : null)
const invalid = computed(() => [...draft.value.to, ...draft.value.cc, ...draft.value.bcc].filter(a => !looksLikeAddress(a)))
const hasRecipient = computed(() => draft.value.to.length + draft.value.cc.length + draft.value.bcc.length > 0)
const attachedSize = computed(() => draft.value.attachments.reduce((sum, a) => sum + a.size, 0))
const tooHeavy = computed(() => attachedSize.value > MAX_ATTACHMENTS)
/** Un envoi de démonstration n'a pas de source à relire : ses pièces jointes ne pourraient plus s'ouvrir. */
const demo = computed(() => account.value?.kind === 'demo')
const demoAttachments = computed(() => demo.value && draft.value.attachments.length > 0)
const hasContent = computed(() => draft.value.body.trim() !== '' || draft.value.attachments.length > 0)
const canSend = computed(() => draft.value.ready && draft.value.accountId !== null && hasRecipient.value && invalid.value.length === 0 && hasContent.value && !tooHeavy.value && !demoAttachments.value && !composer.sending)
const summary = computed(() => {
  const names = (list: string[]) => list.map(a => a.replace(/^"?([^"<]+?)"?\s*<.*>$/, '$1')).join(', ')
  const parts = [...(fromLabel.value ? [fromLabel.value] : []), `À ${names(draft.value.to) || '—'}`]
  if (draft.value.cc.length) parts.push(`Cc ${names(draft.value.cc)}`)
  if (draft.value.bcc.length) parts.push(`Cci ${names(draft.value.bcc)}`)
  return parts.join(' · ')
})

function onFocus() {
  if (props.prepare && !draft.value.ready) {
    props.prepare().catch((e) => {
      error.value = `Les destinataires n’ont pas pu être préparés (${e}).`
    })
  }
}

async function send() {
  if (!canSend.value) return
  error.value = null
  try {
    const warning = await composer.send(draft.value)
    toast.add(warning
      ? { title: 'Message envoyé', description: warning, icon: 'i-lucide-triangle-alert', color: 'warning' }
      : { title: 'Message envoyé', icon: 'i-lucide-send' })
    emit('sent')
  }
  catch (e) {
    error.value = String(e)
  }
}

async function attach() {
  onFocus()
  try {
    await composer.attach(draft.value)
  }
  catch (e) {
    error.value = `Fichiers non joints (${e}).`
  }
}

function detach(path: string) {
  draft.value.attachments = draft.value.attachments.filter(a => a.path !== path)
}

function focus() {
  textarea.value?.textareaRef?.focus()
}

// Réponse partie au clavier : le champ garde le focus, la suivante se prépare sans attendre qu'il le reprenne.
watch(() => draft.value.ready, (ready) => {
  const field = textarea.value?.textareaRef
  if (!ready && field && document.activeElement === field) onFocus()
})

watch(() => composer.replyRequests, () => {
  if (props.mode === 'reply') focus()
})

onMounted(() => {
  if (props.mode === 'new') focus()
})

/** Pause d'écriture après laquelle le brouillon se range sur le serveur. */
const AUTOSAVE = 2000
const saveSoon = useDebounceFn((d: ComposeDraft) => composer.saveDraft(d), AUTOSAVE)
const content = computed(() => {
  const d = draft.value
  return JSON.stringify([d.accountId, d.from, d.to, d.cc, d.bcc, d.subject, d.body, d.attachments.map(a => a.path), d.ready])
})
watch(content, () => {
  void saveSoon(draft.value)
})
// Une autre réponse prend la place (autre fil) : celle qu'on quitte est rangée sans attendre.
watch(draft, (_, previous) => {
  if (previous) void composer.saveDraft(previous)
})
onBeforeUnmount(() => {
  void composer.saveDraft(draft.value)
})

const savedTime = new Intl.DateTimeFormat('fr-FR', { hour: '2-digit', minute: '2-digit' })
const saveState = computed(() => {
  const d = draft.value
  if (d.saveError) return { label: 'Brouillon non enregistré sur le serveur', title: d.saveError, class: 'text-warning' }
  if (d.savedAt) return { label: `Brouillon enregistré à ${savedTime.format(d.savedAt)}`, title: undefined, class: '' }
  return null
})

async function discard() {
  try {
    if (props.mode === 'new') await composer.discardNew()
    else if (props.draftKey !== undefined) await composer.discardReply(props.draftKey)
  }
  catch (e) {
    toast.add({ title: 'Brouillon non supprimé du serveur', description: String(e), color: 'error', icon: 'i-lucide-circle-alert' })
  }
}
</script>

<template>
  <form
    class="flex flex-col gap-2.5"
    @submit.prevent="send"
  >
    <template v-if="mode === 'new'">
      <UFormField
        label="De"
        orientation="horizontal"
        :ui="{ root: 'items-center gap-3', label: 'w-12 text-muted', container: 'flex-1' }"
      >
        <USelect
          v-model="senderModel"
          :disabled="composer.sending"
          :items="senderItems"
          class="w-full"
        />
      </UFormField>
    </template>
    <div
      v-else
      class="flex items-baseline gap-2 text-xs text-muted"
    >
      <span class="font-semibold">Répondre dans le fil</span>
      <span
        v-if="draft.ready && !editingRecipients"
        class="min-w-0 flex-1 truncate"
        :title="summary"
      >{{ summary }}</span>
      <span
        v-else
        class="flex-1"
      />
      <UButton
        v-if="draft.ready && !editingRecipients"
        label="Modifier"
        color="neutral"
        variant="link"
        size="xs"
        class="p-0"
        @click="editingRecipients = true"
      />
    </div>

    <template v-if="editingRecipients && draft.ready">
      <UFormField
        v-if="mode === 'reply' && replySenderItems.length > 1"
        label="De"
        orientation="horizontal"
        :ui="{ root: 'items-center gap-3', label: 'w-12 text-muted', container: 'flex-1' }"
      >
        <USelect
          v-model="senderModel"
          :disabled="composer.sending"
          :items="replySenderItems"
          class="w-full"
        />
      </UFormField>
      <UFormField
        label="À"
        orientation="horizontal"
        :ui="{ root: 'items-center gap-3', label: 'w-12 text-muted', container: 'flex-1' }"
      >
        <div class="flex items-center gap-2">
          <AddressInput
            v-model="draft.to"
            placeholder="destinataire@exemple.fr"
            :disabled="composer.sending"
          />
          <UButton
            v-if="!copies"
            label="Cc / Cci"
            color="neutral"
            variant="link"
            size="xs"
            @click="showCopies = true"
          />
        </div>
      </UFormField>
      <template v-if="copies">
        <UFormField
          label="Cc"
          orientation="horizontal"
          :ui="{ root: 'items-center gap-3', label: 'w-12 text-muted', container: 'flex-1' }"
        >
          <AddressInput
            v-model="draft.cc"
            :disabled="composer.sending"
          />
        </UFormField>
        <UFormField
          label="Cci"
          orientation="horizontal"
          :ui="{ root: 'items-center gap-3', label: 'w-12 text-muted', container: 'flex-1' }"
        >
          <AddressInput
            v-model="draft.bcc"
            :disabled="composer.sending"
          />
        </UFormField>
      </template>
    </template>

    <UFormField
      v-if="mode === 'new'"
      label="Objet"
      orientation="horizontal"
      :ui="{ root: 'items-center gap-3', label: 'w-12 text-muted', container: 'flex-1' }"
    >
      <UInput
        v-model="draft.subject"
        :disabled="composer.sending"
        class="w-full"
      />
    </UFormField>

    <UTextarea
      ref="textarea"
      v-model="draft.body"
      :readonly="composer.sending"
      :rows="mode === 'new' ? 12 : 4"
      autoresize
      :maxrows="mode === 'new' ? 30 : 14"
      placeholder="Écris en Markdown : **gras**, _italique_, - listes, [liens](https://…)"
      aria-label="Message"
      class="w-full"
      :ui="{ base: 'font-mono text-[13px] leading-normal' }"
      @focus="onFocus"
      @input="onFocus"
      @keydown.meta.enter.prevent="send"
      @keydown.ctrl.enter.prevent="send"
    />

    <ul
      v-if="draft.attachments.length"
      class="flex flex-wrap gap-2"
      aria-label="Fichiers joints"
    >
      <li
        v-for="a in draft.attachments"
        :key="a.path"
        class="flex max-w-full items-center gap-2 rounded-md border border-default bg-elevated py-1 pr-1 pl-2.5 text-xs"
      >
        <UIcon
          :name="attachmentIcon('', a.name)"
          class="size-4 shrink-0 text-muted"
        />
        <span
          class="truncate font-medium"
          :title="a.path"
        >{{ a.name }}</span>
        <span class="shrink-0 text-muted">{{ formatSize(a.size) }}</span>
        <UButton
          icon="i-lucide-x"
          color="neutral"
          variant="ghost"
          size="xs"
          :aria-label="`Retirer ${a.name}`"
          :disabled="composer.sending"
          @click="detach(a.path)"
        />
      </li>
    </ul>
    <p
      v-if="demoAttachments"
      class="text-xs text-error"
    >
      Les comptes de démonstration n’envoient pas de pièces jointes : retire-les ou choisis un autre compte.
    </p>
    <p
      v-if="tooHeavy"
      class="text-xs text-error"
    >
      Pièces jointes trop lourdes ({{ formatSize(attachedSize) }}) : la plupart des serveurs refusent au-delà de 25 Mo.
    </p>

    <p
      v-if="invalid.length"
      class="text-xs text-error"
    >
      Adresse à vérifier : {{ invalid.join(', ') }}
    </p>
    <p
      v-if="error"
      class="text-xs text-error"
    >
      {{ error }}
    </p>

    <div class="flex flex-wrap items-center gap-2.5 text-xs text-muted">
      <span>Markdown → HTML + texte</span>
      <span>·</span>
      <span>{{ account ? `Signature : ${account.label}` : 'Choisis un compte' }}</span>
      <template v-if="saveState">
        <span>·</span>
        <span
          :class="saveState.class"
          :title="saveState.title"
        >{{ saveState.label }}</span>
      </template>
      <UButton
        icon="i-lucide-paperclip"
        label="Joindre"
        :disabled="composer.sending || demo"
        :title="demo ? 'Pas de pièce jointe depuis un compte de démonstration' : undefined"
        color="neutral"
        variant="ghost"
        size="sm"
        class="ml-auto"
        @click="attach"
      />
      <UButton
        v-if="mode === 'new' || hasContent || draft.draftId"
        icon="i-lucide-trash-2"
        color="neutral"
        variant="ghost"
        size="sm"
        aria-label="Supprimer le brouillon"
        :disabled="composer.sending"
        title="Supprimer le brouillon"
        @click="discard"
      />
      <UButton
        type="submit"
        :loading="composer.sending"
        :disabled="!canSend"
        class="font-semibold"
      >
        Envoyer
        <UKbd
          value="meta"
          size="sm"
        />
        <UKbd
          value="enter"
          size="sm"
        />
      </UButton>
    </div>
  </form>
</template>

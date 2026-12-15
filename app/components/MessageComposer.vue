<script setup lang="ts">
import { useI18n } from 'vue-i18n'
import { MAX_ATTACHMENTS, emptyDraft } from '~/stores/composer'
import { insertImage, keptAttachments, pastedIn, pendingImage } from '~/utils/pastedImages'
import type { ComposeDraft } from '~/stores/composer'
import { intlLocale } from '~/i18n'
import { commands } from '~/bindings'
import { objectKey } from '~/utils/objectKey'

/** Zone de rédaction : sous le fil pour répondre, ou seule pour un nouveau message (champs De / À / Objet). */
const props = defineProps<{
  mode: 'reply' | 'new'
  /** Réponse : sa clé dans le store de rédaction. */
  draftKey?: string
  /** Réponse : appelé à la première saisie pour charger ses destinataires. */
  prepare?: () => Promise<void>
}>()
const emit = defineEmits<{ sent: [] }>()

const { t } = useI18n()
const mail = useMailStore()
const composer = useComposerStore()
const toast = useToast()

/** Le brouillon appartient au store : il survit à la fermeture du drawer. */
const draft = computed(() => (props.mode === 'new' ? composer.fresh : props.draftKey === undefined ? undefined : composer.replies[props.draftKey]) ?? emptyDraft(null))

const textarea = ref<{ textareaRef?: HTMLTextAreaElement }>()
const editor = ref<{ focus: () => void, focused: () => boolean, settle: (place: string, name: string | null, alt: string) => void }>()
/** Éditeur visuel, ou Markdown tel quel : le choix est gardé d'une rédaction à l'autre. */
const visual = computed({
  get: () => mail.prefs.composerMode === 'visual',
  set: (on: boolean) => void mail.savePrefs({ composerMode: on ? 'visual' : 'markdown' }),
})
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
const fromLabel = computed(() => draft.value.from ? t('composer.summary.from', { address: draft.value.from }) : null)
const invalid = computed(() => [...draft.value.to, ...draft.value.cc, ...draft.value.bcc].filter(a => !looksLikeAddress(a)))
const hasRecipient = computed(() => draft.value.to.length + draft.value.cc.length + draft.value.bcc.length > 0)
/** Pièces jointes qui partiront, celles collées dans le texte (`inline`) à leur place. Une image collée puis retirée du texte n'en fait plus partie. */
const attached = computed(() => keptAttachments(draft.value.body, draft.value.attachments).map(a => ({ ...a, inline: pastedIn(draft.value.body, a.name) })))
const attachedSize = computed(() => attached.value.reduce((sum, a) => sum + a.size, 0))
const tooHeavy = computed(() => attachedSize.value > MAX_ATTACHMENTS)
/** Un envoi de démonstration n'a pas de source à relire : ses pièces jointes ne pourraient plus s'ouvrir. */
const demo = computed(() => account.value?.kind === 'demo')
const demoAttachments = computed(() => demo.value && attached.value.length > 0)
const hasContent = computed(() => draft.value.body.trim() !== '' || attached.value.length > 0)
const canSend = computed(() => draft.value.ready && draft.value.accountId !== null && hasRecipient.value && invalid.value.length === 0 && hasContent.value && !tooHeavy.value && !demoAttachments.value && !composer.sending && draft.value.pasting === 0)
const summary = computed(() => {
  const names = (list: string[]) => list.map(a => a.replace(/^"?([^"<]+?)"?\s*<.*>$/, '$1')).join(', ')
  const parts = [...(fromLabel.value ? [fromLabel.value] : []), t('composer.summary.to', { names: names(draft.value.to) || '—' })]
  if (draft.value.cc.length) parts.push(t('composer.summary.cc', { names: names(draft.value.cc) }))
  if (draft.value.bcc.length) parts.push(t('composer.summary.bcc', { names: names(draft.value.bcc) }))
  return parts.join(' · ')
})

function onFocus() {
  if (props.prepare && !draft.value.ready) {
    props.prepare().catch((e) => {
      error.value = t('composer.recipientsFailed', { error: String(e) })
    })
  }
}

async function send() {
  if (!canSend.value) return
  error.value = null
  // Envoi au clavier : l'éditeur visuel, en lecture seule le temps de l'envoi puis recréé pour le brouillon suivant, reprend le focus.
  const typing = visual.value && editor.value?.focused()
  try {
    const warning = await composer.send(draft.value)
    if (typing) void nextTick(() => editor.value?.focus())
    toast.add(warning
      ? { title: t('composer.sent'), description: warning, icon: 'i-lucide-triangle-alert', color: 'warning' }
      : { title: t('composer.sent'), icon: 'i-lucide-send' })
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
    error.value = t('composer.attachFailed', { error: String(e) })
  }
}

function detach(path: string) {
  if (!composer.detach(draft.value, path)) {
    error.value = t('composer.stillInText')
    return
  }
  // Une image collée reste au brouillon, pour une annulation : son aperçu aussi.
  if (draft.value.attachments.some(a => a.path === path)) return
  const preview = previews.get(path)
  if (preview) URL.revokeObjectURL(preview)
  previews.delete(path)
}

/** Aperçu des images du texte, par chemin : celui d'un collage tout de suite, sinon lu depuis le fichier. */
const previews = reactive(new Map<string, string>())
const loadingPreviews = new Map<string, Promise<string | null>>()
let mounted = true
onBeforeUnmount(() => {
  mounted = false
  previews.forEach(url => URL.revokeObjectURL(url))
})

function previewOf(path: string): Promise<string | null> {
  const known = previews.get(path)
  if (known) return Promise.resolve(known)
  let loading = loadingPreviews.get(path)
  if (!loading) {
    loading = commands.imagePreview(path).then((url) => {
      if (!previews.has(path)) previews.set(path, url)
      return previews.get(path)!
    }, () => {
      loadingPreviews.delete(path)
      return null
    })
    loadingPreviews.set(path, loading)
  }
  return loading
}

/** Aperçu de l'image collée `name` (`cid:name`) dans l'éditeur visuel. */
function previewImage(name: string): Promise<string | null> {
  const file = draft.value.attachments.find(a => a.name === name)
  return file ? previewOf(file.path) : Promise.resolve(null)
}

// Les images du texte ont leur vignette dans la liste des pièces jointes.
watch(attached, (files) => {
  for (const f of files) if (f.inline) void previewOf(f.path)
}, { immediate: true })

type Swapped = { at: number, delta: number }
/** Une image collée (capture d'écran…) se place au curseur et part avec le message. Sa place est réservée tout de suite par `reserve` : la saisie qui continue pendant le collage ne la déplace pas. `keepCaret` : appelé juste avant que la place change de longueur, il renvoie de quoi remettre le curseur où il était. */
function pasteImages(images: File[], reserve: (places: string[]) => void, keepCaret?: () => ((swapped: Swapped) => void) | undefined): boolean {
  if (composer.sending) return false
  if (demo.value) {
    error.value = t('composer.attachDemo')
    return true
  }
  onFocus()
  const target = draft.value
  const places = images.map(() => pendingImage())
  reserve(places)
  void Promise.all(images.map(async (image, i) => {
    try {
      const alt = t('composer.pastedImage')
      // L'éditeur visuel place l'image lui-même, hors de son historique : une annulation ne ramène pas la place réservée. Son aperçu est l'image telle qu'elle part (allégée s'il le faut), connue avant : rien à relire du fichier.
      let restoreCaret: ((swapped: Swapped) => void) | undefined
      const settle = (into: ComposeDraft, place: string, name: string | null, sent?: Blob) => {
        const file = name === null ? undefined : into.attachments.find(a => a.name === name)
        if (file && sent && mounted && !previews.has(file.path)) previews.set(file.path, URL.createObjectURL(sent))
        if (into !== draft.value) return
        // Le curseur d'avant le remplacement : le champ peut être mis à jour avant la suite.
        if (name !== null) restoreCaret = keepCaret?.()
        editor.value?.settle(place, name, alt)
      }
      const { swapped } = await composer.pasteImage(target, image, places[i]!, alt, settle)
      if (swapped && draft.value === target) restoreCaret?.(swapped)
    }
    catch (e) {
      error.value = t('composer.pasteFailed', { error: String(e) })
    }
  }))
  return true
}

/** Collage dans le champ Markdown. Un collage qui porte aussi du texte (tableur, traitement de texte) colle son texte. */
function onPaste(event: ClipboardEvent) {
  const data = event.clipboardData
  const images = [...(data?.files ?? [])].filter(f => f.type.startsWith('image/'))
  if (!images.length || data?.types.includes('text/plain')) return
  const field = textarea.value?.textareaRef
  const handled = pasteImages(images, (places) => {
    const target = draft.value
    let start = field?.selectionStart ?? target.body.length
    let end = field?.selectionEnd ?? target.body.length
    for (const place of places) {
      const inserted = insertImage(target.body, start, end, '…', place)
      target.body = inserted.body
      start = end = inserted.cursor
    }
    if (field) void nextTick(() => field.setSelectionRange(start, start))
  }, () => {
    // Le texte change de longueur à la place réservée : le curseur reste où il était.
    if (!field || document.activeElement !== field) return
    const [start, end] = [field.selectionStart, field.selectionEnd]
    return (swapped) => {
      const shift = (at: number) => (at > swapped.at ? at + swapped.delta : at)
      void nextTick(() => field.setSelectionRange(shift(start), shift(end)))
    }
  })
  if (handled) event.preventDefault()
}

function focus() {
  if (visual.value) editor.value?.focus()
  else textarea.value?.textareaRef?.focus()
}

// Réponse partie au clavier : le champ garde le focus, la suivante se prépare sans attendre qu'il le reprenne.
watch(() => draft.value.ready, (ready) => {
  const field = textarea.value?.textareaRef
  const focused = visual.value ? editor.value?.focused() : field && document.activeElement === field
  if (!ready && focused) onFocus()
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

const saveState = computed(() => {
  const d = draft.value
  if (d.saveError) return { label: t('composer.saveState.notSaved'), title: d.saveError, class: 'text-warning' }
  if (d.savedAt) return { label: t('composer.saveState.savedAt', { time: new Intl.DateTimeFormat(intlLocale(), { hour: '2-digit', minute: '2-digit' }).format(d.savedAt) }), title: undefined, class: '' }
  return null
})

async function discard() {
  try {
    if (props.mode === 'new') await composer.discardNew()
    else if (props.draftKey !== undefined) await composer.discardReply(props.draftKey)
  }
  catch (e) {
    toast.add({ title: t('composer.discardFailed'), description: String(e), color: 'error', icon: 'i-lucide-circle-alert' })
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
        :label="t('composer.fields.from')"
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
      <span class="font-semibold">{{ t('composer.replyInThread') }}</span>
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
        :label="t('common.edit')"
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
        :label="t('composer.fields.from')"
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
        :label="t('composer.fields.to')"
        orientation="horizontal"
        :ui="{ root: 'items-center gap-3', label: 'w-12 text-muted', container: 'flex-1' }"
      >
        <div class="flex items-center gap-2">
          <AddressInput
            v-model="draft.to"
            :placeholder="t('composer.fields.toPlaceholder')"
            :disabled="composer.sending"
          />
          <UButton
            v-if="!copies"
            :label="t('composer.fields.showCopies')"
            color="neutral"
            variant="link"
            size="xs"
            @click="showCopies = true"
          />
        </div>
      </UFormField>
      <template v-if="copies">
        <UFormField
          :label="t('composer.fields.cc')"
          orientation="horizontal"
          :ui="{ root: 'items-center gap-3', label: 'w-12 text-muted', container: 'flex-1' }"
        >
          <AddressInput
            v-model="draft.cc"
            :disabled="composer.sending"
          />
        </UFormField>
        <UFormField
          :label="t('composer.fields.bcc')"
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
      :label="t('composer.fields.subject')"
      orientation="horizontal"
      :ui="{ root: 'items-center gap-3', label: 'w-12 text-muted', container: 'flex-1' }"
    >
      <UInput
        v-model="draft.subject"
        :disabled="composer.sending"
        class="w-full"
      />
    </UFormField>

    <!-- Recréé quand un autre brouillon prend la place (réponse envoyée, autre fil, brouillon repris) : l'historique de l'ancien ramènerait son texte et ses images. -->
    <ComposerEditor
      v-if="visual"
      :key="`${objectKey(draft)}:${draft.loads}`"
      ref="editor"
      v-model="draft.body"
      :readonly="composer.sending"
      :compact="mode === 'reply'"
      :preview="previewImage"
      :paste-images="pasteImages"
      @focus="onFocus"
      @update:model-value="onFocus"
      @submit="send"
    />
    <UTextarea
      v-else
      ref="textarea"
      v-model="draft.body"
      :readonly="composer.sending"
      :rows="mode === 'new' ? 12 : 4"
      autoresize
      :maxrows="mode === 'new' ? 30 : 14"
      :placeholder="t('composer.bodyPlaceholder')"
      :aria-label="t('composer.bodyLabel')"
      class="w-full"
      :ui="{ base: 'font-mono text-[13px] leading-normal' }"
      @focus="onFocus"
      @input="onFocus"
      @paste="onPaste"
      @keydown.meta.enter.prevent="send"
      @keydown.ctrl.enter.prevent="send"
    />

    <ul
      v-if="attached.length"
      class="flex flex-wrap gap-2"
      :aria-label="t('composer.attachmentsLabel')"
    >
      <li
        v-for="a in attached"
        :key="a.path"
        class="flex max-w-full items-center gap-2 rounded-md border border-default bg-elevated py-1 pr-1 pl-2.5 text-xs"
      >
        <img
          v-if="a.inline && previews.get(a.path)"
          :src="previews.get(a.path)"
          alt=""
          class="size-6 shrink-0 rounded-sm object-cover"
        >
        <UIcon
          v-else
          :name="a.inline ? 'i-lucide-image' : attachmentIcon('', a.name)"
          class="size-4 shrink-0 text-muted"
        />
        <span
          class="truncate font-medium"
          :title="a.inline ? a.name : a.path"
        >{{ a.inline ? t('composer.inlineImage') : a.name }}</span>
        <span class="shrink-0 text-muted">{{ formatSize(a.size) }}</span>
        <UButton
          icon="i-lucide-x"
          color="neutral"
          variant="ghost"
          size="xs"
          :aria-label="t('composer.removeAttachment', { name: a.name })"
          :disabled="composer.sending"
          @click="detach(a.path)"
        />
      </li>
    </ul>
    <p
      v-if="demoAttachments"
      class="text-xs text-error"
    >
      {{ t('composer.demoAttachments') }}
    </p>
    <p
      v-if="tooHeavy"
      class="text-xs text-error"
    >
      {{ t('composer.tooHeavy', { size: formatSize(attachedSize) }) }}
    </p>

    <p
      v-if="invalid.length"
      class="text-xs text-error"
    >
      {{ t('composer.invalidAddresses', { addresses: invalid.join(', ') }) }}
    </p>
    <p
      v-if="error"
      class="text-xs text-error"
    >
      {{ error }}
    </p>

    <div class="flex flex-wrap items-center gap-2.5 text-xs text-muted">
      <USwitch
        :model-value="!visual"
        :label="t('composer.editor.markdown')"
        :title="t('composer.editor.markdownTitle')"
        size="xs"
        @update:model-value="(on: boolean) => visual = !on"
      />
      <span>·</span>
      <span>{{ account ? t('composer.signatureOf', { account: account.label }) : t('composer.chooseAccount') }}</span>
      <template v-if="saveState">
        <span>·</span>
        <span
          :class="saveState.class"
          :title="saveState.title"
        >{{ saveState.label }}</span>
      </template>
      <UButton
        icon="i-lucide-paperclip"
        :label="t('composer.attach')"
        :disabled="composer.sending || demo"
        :title="demo ? t('composer.attachDemo') : undefined"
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
        :aria-label="t('composer.discardDraft')"
        :disabled="composer.sending"
        :title="t('composer.discardDraft')"
        @click="discard"
      />
      <UButton
        type="submit"
        :loading="composer.sending"
        :disabled="!canSend"
        class="font-semibold"
      >
        {{ t('composer.send') }}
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

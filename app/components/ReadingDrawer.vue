<script setup lang="ts">
import { useI18n } from 'vue-i18n'
import type { ViewMode } from '~/bindings'

const { t } = useI18n()
const mail = useMailStore()
const reader = useReaderStore()
const composer = useComposerStore()
/** Nouveau message plutôt que le fil : le fil ouvert, s'il y en a un, revient à sa fermeture. */
const composing = computed(() => composer.composingNew && composer.fresh !== null)

function close() {
  if (composer.composingNew) composer.closeNew()
  else void reader.close()
}

/** Réponse en cours dans le fil affiché, retrouvée par les messages du fil à chaque rechargement (fusion, nouveau message). */
const replyKey = ref<string | null>(null)
const toast = useToast()
watch(() => reader.thread, (thread) => {
  replyKey.value = thread ? composer.reply(thread) : null
  composer.shownReply = replyKey.value
  if (!thread || !replyKey.value) return
  // Une réponse en brouillon (ici ou dans un autre client) reprend dans la zone de réponse : celle choisie dans la liste, sinon la plus récente.
  const chosen = composer.chosenReply?.threadId === thread.id ? composer.chosenReply.draft : null
  if (chosen) composer.chosenReply = null
  const wanted = chosen ?? thread.draft
  if (!wanted) return
  composer.loadReplyDraft(replyKey.value, wanted, { replace: chosen !== null }).catch((e) => {
    toast.add({ title: t('reader.drawer.draftNotResumed'), description: String(e), color: 'error', icon: 'i-lucide-circle-alert' })
  })
}, { immediate: true })
const reply = computed(() => (replyKey.value ? composer.replies[replyKey.value] : undefined))

function prepareReply() {
  const last = reader.thread?.messages.at(-1)
  return replyKey.value && last ? composer.prepareReply(replyKey.value, last) : Promise.resolve()
}

const root = ref<HTMLElement>()
/** Largeur choisie, enregistrée ; celle affichée est bornée par la place disponible, qui change avec la fenêtre. */
const preferred = ref(mail.prefs.drawerWidth || DRAWER_DEFAULT)
watch(() => mail.prefs.drawerWidth, (w) => {
  if (w) preferred.value = w
})
const available = ref(Number.POSITIVE_INFINITY)
const container = computed(() => root.value?.parentElement)
useResizeObserver(container, ([entry]) => {
  if (entry) available.value = entry.contentRect.width
})
const pinned = computed(() => mail.prefs.drawerPinned)
/** Épinglé et assez de place : en colonne à côté de la liste. Sinon en superposition, la préférence restant gardée. */
const docked = computed(() => pinned.value && canDock(available.value))
const listMin = computed(() => docked.value ? LIST_MIN_DOCKED : LIST_MIN)
const width = computed(() => drawerWidth(preferred.value, available.value, listMin.value))
const account = computed(() => mail.accounts.find(a => a.id === reader.thread?.accountId))
const folders = computed(() => [...new Set(reader.thread?.messages.flatMap(m => m.folders) ?? [])])

const filing = useFiling()
const forwarding = useForward()
/** Transférer, lu / non lu, spam et blocage : moins courants qu'archiver, rangés dans un menu. */
const threadMenu = computed(() => {
  const thread = reader.thread
  if (!thread) return []
  const senders = [...new Set(thread.messages.filter(m => !m.fromMe).map(m => m.from.email))]
  const unread = thread.messages.some(m => m.unread)
  const shown = forwarding.shown()
  return [
    ...(shown === null ? [] : [{ label: t('reader.drawer.forward'), icon: 'i-lucide-forward', kbds: ['F'], onSelect: () => forwarding.forward(shown) }]),
    unread
      ? { label: t('reader.drawer.markRead'), icon: 'i-lucide-mail-open', kbds: ['U'], onSelect: () => reader.setUnread(null, false) }
      : { label: t('reader.drawer.markUnread'), icon: 'i-lucide-mail', kbds: ['U'], onSelect: () => reader.setUnread(null, true) },
    ...(senders.length ? [{ label: t('reader.drawer.spamThread'), icon: 'i-lucide-shield-alert', onSelect: () => filing.spamThread(thread) }] : []),
    ...senders.map(address => ({ label: t('reader.drawer.block', { address }), icon: 'i-lucide-ban', onSelect: () => filing.blockSender(address) })),
  ]
})

const modeOptions = computed<{ value: ViewMode, label: string }[]>(() => [
  { value: 'text', label: t('reader.drawer.modeText') },
  { value: 'clean', label: t('reader.drawer.modeClean') },
  { value: 'full', label: t('reader.drawer.modeFull') },
])
const mode = computed({
  get: () => reader.viewMode,
  set: (value: ViewMode) => { void reader.setViewMode(value) },
})

function resize(w: number) {
  preferred.value = drawerWidth(w, available.value, listMin.value)
}

function save() {
  void mail.savePrefs({ drawerWidth: preferred.value })
}

function startResize(event: PointerEvent) {
  const handle = event.currentTarget as HTMLElement
  handle.setPointerCapture(event.pointerId)
  const x0 = event.clientX
  const w0 = width.value
  const move = (e: PointerEvent) => {
    resize(w0 + (x0 - e.clientX))
  }
  const stop = () => {
    handle.removeEventListener('pointermove', move)
    handle.removeEventListener('pointerup', stop)
    handle.removeEventListener('pointercancel', stop)
    save()
  }
  handle.addEventListener('pointermove', move)
  handle.addEventListener('pointerup', stop)
  handle.addEventListener('pointercancel', stop)
}

function resizeKey(event: KeyboardEvent) {
  const step = event.key === 'ArrowLeft' ? 24 : event.key === 'ArrowRight' ? -24 : 0
  if (!step) return
  event.preventDefault()
  resize(width.value + step)
  save()
}

function resetWidth() {
  resize(DRAWER_DEFAULT)
  save()
}

function togglePin() {
  void mail.savePrefs({ drawerPinned: !pinned.value })
}

// Le message ciblé est amené dans la vue, et y reste pendant que les messages se chargent et prennent leur hauteur, jusqu'à ce que l'utilisateur fasse défiler.
const scroller = ref<HTMLElement>()
const content = ref<HTMLElement>()
let following = false
/** Position donnée par le dernier défilement automatique : tout écart vient de l'utilisateur (molette au-dessus d'un message HTML comprise, qui ne remonte pas jusqu'ici). */
let placedAt = 0

function showFocused() {
  const id = reader.focusId
  if (id === null || !scroller.value) return
  scroller.value.querySelector(`[data-message="${id}"]`)?.scrollIntoView({ block: 'start' })
  placedAt = scroller.value.scrollTop
}

// À chaque demande, même pour le message déjà ciblé que l'utilisateur a fait sortir de la vue.
watch(() => reader.focusRequests, async () => {
  following = reader.focusId !== null
  await nextTick()
  showFocused()
})
useResizeObserver(content, () => {
  if (following) showFocused()
})

function onScroll() {
  if (scroller.value && Math.abs(scroller.value.scrollTop - placedAt) > 1) following = false
}
</script>

<template>
  <button
    v-if="!docked"
    type="button"
    :aria-label="t('reader.drawer.close')"
    class="absolute inset-0 z-10 bg-black/15"
    @click="close()"
  />
  <aside
    ref="root"
    class="z-20 flex min-w-0 flex-col border-l border-default bg-muted"
    :class="docked ? 'relative shrink-0' : 'absolute inset-y-0 right-0 max-w-full shadow-2xl'"
    :style="{ width: `${width}px` }"
  >
    <button
      type="button"
      class="group absolute inset-y-0 -left-[5px] z-10 flex w-2.5 cursor-col-resize items-center justify-center"
      :aria-label="t('reader.drawer.resizeLabel')"
      :title="t('reader.drawer.resizeTitle')"
      @pointerdown="startResize"
      @keydown="resizeKey"
      @dblclick="resetWidth"
    >
      <span class="h-8 w-0.5 rounded-full bg-accented group-hover:bg-primary group-focus-visible:bg-primary" />
    </button>

    <header class="flex items-start gap-3 border-b border-default bg-default px-5 pt-4 pb-3">
      <div class="min-w-0 flex-1">
        <h2 class="selectable mb-1.5 text-[17px] leading-snug font-semibold">
          {{ composing ? t('reader.drawer.newMessage') : reader.thread?.subject || t('reader.drawer.noSubject') }}
        </h2>
        <div
          v-if="!composing"
          class="flex flex-wrap items-center gap-1.5 text-xs text-muted"
        >
          <template v-if="account">
            <span
              class="size-2 rounded-[2px]"
              :style="{ background: account.color }"
            />
            {{ account.label }}
          </template>
          <span
            v-for="folder in folders"
            :key="folder"
            class="rounded-full border border-default bg-elevated px-[7px] py-px text-[11px]"
          >{{ folderLabel(folder) }}</span>
        </div>
      </div>
      <template v-if="!composing && reader.thread">
        <UButton
          v-if="reader.thread.archived"
          icon="i-lucide-inbox"
          color="neutral"
          variant="outline"
          size="sm"
          :aria-label="t('reader.drawer.restore')"
          :title="t('reader.drawer.restore')"
          @click="filing.restoreThread(reader.thread)"
        />
        <UButton
          v-else-if="reader.thread.inInbox"
          icon="i-lucide-archive"
          color="neutral"
          variant="outline"
          size="sm"
          :aria-label="t('reader.drawer.archiveThread')"
          :title="t('reader.drawer.archiveThread')"
          @click="filing.archiveThread(reader.thread)"
        />
        <UButton
          v-if="deletable(reader.thread)"
          icon="i-lucide-trash-2"
          color="neutral"
          variant="outline"
          size="sm"
          :aria-label="t('reader.drawer.deleteThread')"
          :title="t('reader.drawer.deleteThread')"
          @click="filing.deleteThread(reader.thread)"
        />
        <UDropdownMenu
          v-if="threadMenu.length"
          :items="threadMenu"
          :content="{ align: 'end' }"
        >
          <UButton
            icon="i-lucide-ellipsis"
            color="neutral"
            variant="outline"
            size="sm"
            :aria-label="t('reader.drawer.moreActions')"
          />
        </UDropdownMenu>
      </template>
      <UButton
        :icon="pinned ? 'i-lucide-pin-off' : 'i-lucide-pin'"
        color="neutral"
        :variant="pinned ? 'solid' : 'outline'"
        size="sm"
        :aria-label="pinned ? t('reader.drawer.unpin') : t('reader.drawer.pin')"
        :aria-pressed="pinned"
        :title="pinned && !docked ? t('reader.drawer.tooNarrow') : undefined"
        @click="togglePin"
      />
      <UButton
        icon="i-lucide-x"
        color="neutral"
        variant="outline"
        size="sm"
        :aria-label="t('reader.drawer.closeButton')"
        @click="close()"
      />
    </header>

    <div
      v-if="composing && composer.fresh"
      class="min-h-0 flex-1 overflow-y-auto bg-default px-5 py-4"
    >
      <MessageComposer
        mode="new"
        @sent="composer.closeNew()"
      />
    </div>

    <div
      v-if="!composing"
      class="flex items-center gap-2.5 border-b border-default bg-default px-5 py-2 text-xs text-muted"
    >
      <span>{{ t('reader.drawer.view') }}</span>
      <SegmentedControl
        v-model="mode"
        :label="t('reader.drawer.viewLabel')"
        :options="modeOptions"
      />
    </div>

    <div
      v-if="!composing"
      ref="scroller"
      class="min-h-0 flex-1 overflow-y-auto px-5 py-4"
      @scroll.passive="onScroll"
    >
      <div
        ref="content"
        class="flex flex-col gap-3"
      >
        <p
          v-if="reader.error"
          class="text-sm text-error"
        >
          {{ reader.error }}
        </p>
        <MessageCard
          v-for="message in reader.thread?.messages"
          :key="message.id"
          :data-message="message.id"
          :message="message"
          :mode="reader.viewMode"
          :focused="message.id === reader.focusId"
        />
      </div>
    </div>

    <div
      v-if="!composing && reader.thread && reply && replyKey"
      class="max-h-[60%] shrink-0 overflow-y-auto border-t border-default bg-default px-5 pt-3 pb-4"
    >
      <MessageComposer
        :key="replyKey ?? ''"
        mode="reply"
        :draft-key="replyKey ?? undefined"
        :prepare="prepareReply"
      />
    </div>
  </aside>
</template>

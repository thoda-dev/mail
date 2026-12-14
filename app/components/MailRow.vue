<script setup lang="ts">
import { useI18n } from 'vue-i18n'
import type { DropdownMenuItem } from '@nuxt/ui'
import { commands } from '~/bindings'
import type { ListRow_Serialize, ThreadView_Serialize } from '~/bindings'

const props = defineProps<{ row: ListRow_Serialize, expanded: boolean }>()
const emit = defineEmits<{ toggle: [] }>()

const { t } = useI18n()
const mail = useMailStore()
const openRow = useOpenRow()
const shown = useShown()
/** Brouillon : ses destinataires à la place des expéditeurs. */
const isDraft = computed(() => mail.prefs.filter === 'drafts' && props.row.messageId !== null)
const from = computed(() => {
  if (!isDraft.value) return props.row.senders.join(', ')
  return props.row.senders.length ? t('list.row.toRecipients', { recipients: props.row.senders.join(', ') }) : t('list.row.noRecipient')
})
const now = useNow()
const time = computed(() => formatListDate(props.row.date, now.value))
/** Le fil ouvert, ou dans les Brouillons, le brouillon en rédaction. */
const selected = computed(() => shownRow(props.row, shown.value))
const isOpen = computed(() => selected.value.open)
const foldable = computed(() => props.row.messageId === null && props.row.messageCount > 1)
/** Une réponse en brouillon : le nombre de messages de son fil n'est pas le sien. */
const count = computed(() => (isDraft.value ? 1 : props.row.messageCount))

const messages = useThreadMessages(() => props.row, () => props.expanded)

function open(messageId: number | null = props.row.messageId) {
  void openRow(props.row, messageId)
}

const actions = useMailActions()
/** Fil chargé à l'ouverture du menu (clic droit) : ses messages décident des actions proposées. */
const loaded = ref<ThreadView_Serialize | null>(null)
async function loadMenu(open: boolean) {
  if (!open) return
  if (loaded.value?.id !== props.row.threadId) loaded.value = null
  const thread = await commands.openThread(props.row.threadId, props.row.messageId).catch(() => null)
  if (thread?.id === props.row.threadId) loaded.value = thread
}
/** En mode Lignes, les actions du message de la ligne ; sinon celles du fil. Pas de menu dans les Brouillons. */
const menu = computed<DropdownMenuItem[]>(() => {
  const thread = loaded.value
  if (!thread) return []
  if (props.row.messageId === null) return actions.threadItems(thread)
  const message = thread.messages.find(m => m.id === props.row.messageId)
  return message ? actions.messageItems(thread.id, message) : []
})

const root = ref<HTMLElement>()
/** Ligne ouverte au clavier (j / k) : elle reste visible dans la liste. */
const current = computed(() => selected.value.exact)
watch(current, (now) => {
  if (now) root.value?.scrollIntoView({ block: 'nearest' })
})
</script>

<template>
  <UContextMenu
    :items="menu"
    :disabled="mail.prefs.filter === 'drafts'"
    @update:open="loadMenu"
  >
    <div
      ref="root"
      class="relative scroll-mt-8 border-b border-muted"
      :class="isOpen ? 'bg-elevated' : row.unread ? 'bg-default' : 'bg-muted'"
    >
      <!-- Non lu : une barre d'accent, visible en faisant défiler ; les lus passent en gris. -->
      <span
        v-if="row.unread"
        class="absolute inset-y-0 left-0 w-[3px] bg-primary"
      />
      <div class="flex items-center gap-2 pr-5 pl-2">
        <button
          v-if="foldable"
          type="button"
          class="flex size-8 shrink-0 items-center justify-center rounded-md text-muted hover:text-default"
          :aria-label="expanded ? t('list.row.fold') : t('list.row.unfold')"
          :aria-expanded="expanded"
          @click="emit('toggle')"
        >
          <UIcon
            name="i-lucide-chevron-right"
            class="size-4 transition-transform"
            :class="expanded ? 'rotate-90' : ''"
          />
        </button>
        <span
          v-else
          class="w-8 shrink-0"
        />
        <button
          type="button"
          class="flex min-w-0 flex-1 items-center gap-3 py-3.5 text-left"
          @click="open()"
        >
          <span
            v-if="row.unread"
            class="sr-only"
          >{{ t('list.row.unread') }}</span>
          <span
            class="size-2 shrink-0 rounded-[2px]"
            :style="{ background: row.accountColor }"
            :title="row.accountLabel"
          />
          <span
            class="w-[30%] max-w-[180px] min-w-24 shrink-0 truncate"
            :class="row.unread ? 'font-semibold text-highlighted' : 'text-toned'"
          >
            {{ from }}<span
              v-if="count > 1"
              class="font-normal text-muted"
            > · {{ count }}</span>
          </span>
          <span class="min-w-0 flex-1 truncate">
            <span :class="row.unread ? 'font-semibold text-highlighted' : 'text-toned'">{{ row.subject }}</span>
            <span
              v-if="row.snippet"
              :class="row.unread ? 'text-muted' : 'text-dimmed'"
            > — {{ row.snippet }}</span>
          </span>
          <UIcon
            v-if="row.hasAttachments"
            name="i-lucide-paperclip"
            class="size-3.5 shrink-0 text-muted"
            :title="t('list.row.attachments')"
            :aria-label="t('list.row.attachments')"
          />
          <span class="flex shrink-0 gap-1">
            <span
              v-for="folder in row.folders"
              :key="folder"
              class="rounded-full border border-default bg-elevated px-[7px] py-0.5 text-[11px] font-medium text-toned"
            >{{ folderLabel(folder) }}</span>
          </span>
          <span class="w-[52px] shrink-0 text-right text-xs text-muted">{{ time }}</span>
        </button>
      </div>

      <div
        v-if="expanded && messages.length"
        class="mr-5 mb-2.5 ml-[72px] flex flex-col border-l-2 border-default"
      >
        <button
          v-for="message in messages"
          :key="message.id"
          type="button"
          class="flex items-center gap-2.5 px-3 py-1.5 text-left text-xs text-muted hover:bg-elevated"
          @click="open(message.id)"
        >
          <span
            class="w-[120px] shrink-0 truncate font-semibold"
            :class="message.fromMe ? 'text-primary' : 'text-toned'"
          >{{ message.fromMe ? t('list.row.me') : (message.from.name?.trim() || message.from.email) }}</span>
          <span class="min-w-0 flex-1 truncate">{{ message.snippet }}</span>
          <UIcon
            v-if="message.hasAttachments"
            name="i-lucide-paperclip"
            class="size-3 shrink-0"
            :title="t('list.row.attachments')"
            :aria-label="t('list.row.attachments')"
          />
          <span class="shrink-0">{{ formatListDate(message.date, now) }}</span>
        </button>
      </div>
    </div>
  </UContextMenu>
</template>

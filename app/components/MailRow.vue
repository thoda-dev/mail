<script setup lang="ts">
import type { ListRow_Serialize } from '~/bindings'

const props = defineProps<{ row: ListRow_Serialize, expanded: boolean }>()
const emit = defineEmits<{ toggle: [] }>()

const reader = useReaderStore()
const from = computed(() => props.row.senders.join(', '))
const now = useNow()
const time = computed(() => formatListDate(props.row.date, now.value))
const isOpen = computed(() => reader.thread?.id === props.row.threadId)
const foldable = computed(() => props.row.messageId === null && props.row.messageCount > 1)

const messages = useThreadMessages(() => props.row, () => props.expanded)

function open(messageId: number | null = props.row.messageId) {
  void reader.open(props.row.threadId, messageId)
}

const root = ref<HTMLElement>()
/** Ligne ouverte au clavier (j / k) : elle reste visible dans la liste. */
const current = computed(() => isOpen.value && (props.row.messageId === null || props.row.messageId === reader.focusId))
watch(current, (now) => {
  if (now) root.value?.scrollIntoView({ block: 'nearest' })
})
</script>

<template>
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
        :aria-label="expanded ? 'Replier le fil' : 'Déplier le fil'"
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
        >Non lu</span>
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
            v-if="row.messageCount > 1"
            class="font-normal text-muted"
          > · {{ row.messageCount }}</span>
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
          title="Pièces jointes"
          aria-label="Pièces jointes"
        />
        <span class="flex shrink-0 gap-1">
          <span
            v-for="folder in row.folders"
            :key="folder"
            class="rounded-full border border-default bg-elevated px-[7px] py-0.5 text-[11px] font-medium text-toned"
          >{{ folder }}</span>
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
        >{{ message.fromMe ? 'moi' : (message.from.name?.trim() || message.from.email) }}</span>
        <span class="min-w-0 flex-1 truncate">{{ message.snippet }}</span>
        <UIcon
          v-if="message.hasAttachments"
          name="i-lucide-paperclip"
          class="size-3 shrink-0"
          title="Pièces jointes"
          aria-label="Pièces jointes"
        />
        <span class="shrink-0">{{ formatListDate(message.date, now) }}</span>
      </button>
    </div>
  </div>
</template>

<script setup lang="ts">
import type { DropdownMenuItem } from '@nuxt/ui'
import { useI18n } from 'vue-i18n'
import type { MessageSummary_Serialize, ViewMode } from '~/bindings'

const props = defineProps<{ message: MessageSummary_Serialize, mode: ViewMode, focused: boolean }>()

const { t } = useI18n()

/** Images distantes chargées à la demande, pour ce message seulement. */
const remoteImages = ref(false)
const { content, error, loading, retry } = useMessageContent(() => props.message, () => props.mode, remoteImages)
const blocked = computed(() => content.value?.blockedImages ?? 0)
const backgrounds = computed(() => content.value?.blockedBackgrounds ?? 0)

/** Citation dépliée ou repliée par l'utilisateur ; sinon, selon qu'elle reprend ou non des messages du fil. */
const quoteChoice = ref<boolean | null>(null)
const signatureOpen = ref(false)
watch(() => props.message.id, () => {
  quoteChoice.value = null
  signatureOpen.value = false
})
const quote = computed(() => liveQuote(content.value?.quote ?? null, props.message.quoteInThread))
const quoteOpen = computed(() => quote.value !== null && (quoteChoice.value ?? quoteOpenByDefault(quote.value)))
const mono = computed(() => props.mode === 'text' ? 'font-mono text-[13px]' : '')

const name = computed(() => props.message.fromMe ? t('reader.message.me') : (props.message.from.name?.trim() || props.message.from.email))
const initials = computed(() =>
  name.value.split(/[\s.@_-]+/).filter(Boolean).map(w => w[0]).join('').slice(0, 2).toUpperCase(),
)
const recipients = computed(() =>
  [...props.message.to, ...props.message.cc].map(a => a.name?.trim() || a.email).join(', '),
)
const now = useNow()
const date = computed(() => formatMessageDate(props.message.date, now.value))

const filing = useFiling()
const mail = useMailStore()
const contacts = useContactsStore()
const toast = useToast()

async function saveContact(person: { name: string | null, email: string }) {
  try {
    await contacts.saveAddress(person.name, person.email)
    toast.add({ title: t('reader.message.inContacts', { name: person.name?.trim() || person.email }), icon: 'i-lucide-contact' })
  }
  catch (e) {
    toast.add({ title: t('reader.message.contactNotSaved'), description: String(e), color: 'error', icon: 'i-lucide-circle-alert' })
  }
}

const menu = computed(() => {
  const m = props.message
  const items: DropdownMenuItem[] = []
  if (m.archived) items.push({ label: t('reader.message.restore'), icon: 'i-lucide-inbox', onSelect: () => filing.restoreMessage(m) })
  else if (m.inInbox) items.push({ label: t('reader.message.archive'), icon: 'i-lucide-archive', onSelect: () => filing.archiveMessage(m) })
  if (!m.fromMe) {
    items.push({ label: t('reader.message.spam'), icon: 'i-lucide-shield-alert', onSelect: () => filing.spamMessage(m) })
    items.push({ label: t('reader.message.block', { address: m.from.email }), icon: 'i-lucide-ban', onSelect: () => filing.blockSender(m.from.email) })
  }
  const people = peopleToSave(m, mail.myEmails, contacts.isSaved)
  if (people.length) {
    items.push({
      label: t('reader.message.saveContacts'),
      icon: 'i-lucide-contact',
      children: people.map(person => ({
        label: person.name?.trim() ? `${person.name.trim()} · ${person.email}` : person.email,
        onSelect: () => saveContact(person),
      })),
    })
  }
  return items
})
</script>

<template>
  <article
    class="rounded-[10px] border bg-default px-4 py-3.5"
    :class="[
      message.fromMe ? 'ml-14' : 'mr-14',
      focused ? 'border-primary ring-3 ring-primary/15' : 'border-default',
    ]"
  >
    <header class="mb-2.5 flex items-center gap-2.5">
      <span
        class="flex size-8 shrink-0 items-center justify-center rounded-full text-xs font-semibold"
        :class="message.fromMe ? 'bg-primary text-inverted' : 'bg-accented text-toned'"
      >{{ initials }}</span>
      <div class="selectable min-w-0 flex-1">
        <div class="truncate text-[13px] font-semibold">
          {{ name }}
        </div>
        <div class="truncate text-xs text-muted">
          {{ message.from.email }}<span v-if="recipients"> → {{ recipients }}</span>
        </div>
      </div>
      <UIcon
        v-if="message.hasAttachments"
        name="i-lucide-paperclip"
        class="size-3.5 shrink-0 text-muted"
        :title="t('reader.message.attachments')"
      />
      <span class="shrink-0 text-xs text-muted">{{ date }}</span>
      <UDropdownMenu
        v-if="menu.length"
        :items="menu"
        :content="{ align: 'end' }"
      >
        <UButton
          icon="i-lucide-ellipsis"
          color="neutral"
          variant="ghost"
          size="xs"
          :aria-label="t('reader.message.actions')"
        />
      </UDropdownMenu>
    </header>

    <div
      v-if="blocked || backgrounds"
      class="mb-2.5 flex items-center gap-2 rounded-md bg-(--thoda-warn-bg) px-2.5 py-2 text-xs text-warning"
    >
      <UIcon
        name="i-lucide-shield"
        class="size-3.5 shrink-0"
      />
      <span class="flex-1">{{ blockedLabel(blocked, backgrounds) }}</span>
      <button
        type="button"
        class="font-semibold underline"
        @click="remoteImages = true"
      >
        {{ t('reader.message.load') }}
      </button>
    </div>

    <div
      v-if="content?.incomplete && !error"
      class="mb-2.5 flex items-center gap-2 rounded-md bg-(--thoda-warn-bg) px-2.5 py-2 text-xs text-warning"
    >
      <UIcon
        name="i-lucide-cloud-off"
        class="size-3.5 shrink-0"
      />
      <span class="flex-1">{{ t('reader.message.incomplete', { reason: content.incomplete }) }}</span>
      <button
        type="button"
        class="font-semibold underline"
        @click="retry()"
      >
        {{ t('reader.message.retry') }}
      </button>
    </div>

    <p
      v-if="error"
      class="flex flex-wrap items-center gap-x-2 text-sm text-error"
    >
      {{ error }}
      <button
        type="button"
        class="font-semibold underline"
        @click="retry()"
      >
        {{ t('reader.message.retry') }}
      </button>
    </p>
    <MessageFrame
      v-else-if="content?.html"
      :html="content.html"
    />
    <div
      v-else-if="content?.text"
      class="selectable text-sm leading-relaxed break-words whitespace-pre-wrap"
      :class="mono"
    >
      {{ content.text }}
    </div>
    <p
      v-else-if="loading"
      class="flex items-center gap-2 text-sm text-muted"
    >
      <UIcon
        name="i-lucide-loader-circle"
        class="size-4 animate-spin"
      />
      {{ t('reader.message.loading') }}
    </p>
    <p
      v-else-if="content && !quote"
      class="text-sm text-muted italic"
    >
      {{ t('reader.message.empty') }}
    </p>

    <template v-if="content?.signature">
      <FoldToggle
        :label="t('reader.message.signature')"
        :open="signatureOpen"
        @toggle="signatureOpen = !signatureOpen"
      />
      <div
        v-if="signatureOpen"
        class="mt-2"
      >
        <MessageFrame
          v-if="content.signature.html"
          :html="content.signature.html"
        />
        <div
          v-else
          class="selectable text-sm leading-relaxed break-words whitespace-pre-wrap text-muted"
          :class="mono"
        >
          {{ content.signature.text }}
        </div>
      </div>
    </template>

    <template v-if="quote">
      <FoldToggle
        :label="quoteLabel(quote)"
        :open="quoteOpen"
        @toggle="quoteChoice = !quoteOpen"
      />
      <div
        v-if="quoteOpen"
        class="mt-2.5 border-l-2 pl-3"
        :class="quote.kind === 'forward' ? 'border-primary' : 'border-accented'"
      >
        <dl
          v-if="quote.headers.length"
          class="selectable mb-2 grid grid-cols-[auto_1fr] gap-x-3 gap-y-0.5 rounded-md bg-elevated px-3 py-2 text-xs"
        >
          <template
            v-for="header in quote.headers"
            :key="header.name"
          >
            <dt class="text-muted">
              {{ header.name }}
            </dt>
            <dd class="min-w-0 break-words">
              {{ header.value }}
            </dd>
          </template>
        </dl>
        <MessageFrame
          v-if="quote.html"
          :html="quote.html"
        />
        <div
          v-else-if="quote.text"
          class="selectable text-[13px] leading-normal break-words whitespace-pre-wrap text-muted"
          :class="mono"
        >
          {{ quote.text }}
        </div>
      </div>
    </template>
    <AttachmentList
      v-if="content?.attachments.length"
      :message-id="message.id"
      :attachments="content.attachments"
    />
  </article>
</template>

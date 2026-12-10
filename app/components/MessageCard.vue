<script setup lang="ts">
import type { MessageSummary_Serialize, ViewMode } from '~/bindings'

const props = defineProps<{ message: MessageSummary_Serialize, mode: ViewMode, focused: boolean }>()

/** Images distantes chargées à la demande, pour ce message seulement. */
const remoteImages = ref(false)
const { content, error, loading, retry } = useMessageContent(() => props.message, () => props.mode, remoteImages)

const name = computed(() => props.message.fromMe ? 'Moi' : (props.message.from.name?.trim() || props.message.from.email))
const initials = computed(() =>
  name.value.split(/[\s.@_-]+/).filter(Boolean).map(w => w[0]).join('').slice(0, 2).toUpperCase(),
)
const recipients = computed(() =>
  [...props.message.to, ...props.message.cc].map(a => a.name?.trim() || a.email).join(', '),
)
const now = useNow()
const date = computed(() => formatMessageDate(props.message.date, now.value))
</script>

<template>
  <article
    class="rounded-[10px] border bg-default px-4 py-3.5"
    :class="[
      message.fromMe ? 'ml-8' : 'mr-8',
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
        title="Pièces jointes"
      />
      <span class="shrink-0 text-xs text-muted">{{ date }}</span>
    </header>

    <div
      v-if="content?.blockedImages"
      class="mb-2.5 flex items-center gap-2 rounded-md bg-(--thoda-warn-bg) px-2.5 py-2 text-xs text-warning"
    >
      <UIcon
        name="i-lucide-shield"
        class="size-3.5 shrink-0"
      />
      <span class="flex-1">{{ content.blockedImages }} {{ content.blockedImages > 1 ? 'images distantes bloquées' : 'image distante bloquée' }} — aucun pixel de suivi chargé</span>
      <button
        type="button"
        class="font-semibold underline"
        @click="remoteImages = true"
      >
        Charger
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
      <span class="flex-1">Version en cache, peut-être incomplète : le message n’a pas pu être téléchargé ({{ content.incomplete }}).</span>
      <button
        type="button"
        class="font-semibold underline"
        @click="retry()"
      >
        Réessayer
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
        Réessayer
      </button>
    </p>
    <MessageFrame
      v-else-if="content?.html"
      :html="content.html"
    />
    <div
      v-else-if="content?.text"
      class="selectable text-sm leading-relaxed break-words whitespace-pre-wrap"
      :class="mode === 'text' ? 'font-mono text-[13px]' : ''"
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
      Chargement du message…
    </p>
    <p
      v-else-if="content"
      class="text-sm text-muted italic"
    >
      Message vide.
    </p>
  </article>
</template>

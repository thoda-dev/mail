<script setup lang="ts">
import type { ListRow_Serialize } from '~/bindings'

const props = defineProps<{ row: ListRow_Serialize }>()

const from = computed(() => props.row.senders.join(', '))
// Dépend de l'heure courante, actualisée au changement de jour.
const now = useNow()
const time = computed(() => formatListDate(props.row.date, now.value))
</script>

<template>
  <div
    class="border-b border-muted"
    :class="row.unread ? 'bg-default' : 'bg-muted'"
  >
    <div class="flex items-center gap-2 pr-5 pl-2">
      <!-- Emplacement de la flèche d'accordéon (jalon 3). -->
      <span class="w-8 shrink-0" />
      <div class="flex min-w-0 flex-1 items-center gap-3 py-3.5">
        <span
          class="size-1.5 shrink-0 rounded-full"
          :class="row.unread ? 'bg-primary' : 'bg-transparent'"
        />
        <span
          class="size-2 shrink-0 rounded-[2px]"
          :style="{ background: row.accountColor }"
          :title="row.accountLabel"
        />
        <span
          class="w-[180px] shrink-0 truncate"
          :class="row.unread ? 'font-semibold' : ''"
        >
          {{ from }}<span
            v-if="row.messageCount > 1"
            class="font-normal text-muted"
          > · {{ row.messageCount }}</span>
        </span>
        <span class="min-w-0 flex-1 truncate">
          <span :class="row.unread ? 'font-semibold' : ''">{{ row.subject }}</span>
          <span
            v-if="row.snippet"
            class="text-muted"
          > — {{ row.snippet }}</span>
        </span>
        <span class="flex shrink-0 gap-1">
          <span
            v-for="folder in row.folders"
            :key="folder"
            class="rounded-full border border-default bg-elevated px-[7px] py-0.5 text-[11px] font-medium text-toned"
          >{{ folder }}</span>
        </span>
        <span class="w-[52px] shrink-0 text-right text-xs text-muted">{{ time }}</span>
      </div>
    </div>
  </div>
</template>

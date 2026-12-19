<script setup lang="ts">
import { useI18n } from 'vue-i18n'
import type { DropdownMenuItem } from '@nuxt/ui'
import { CalendarDate } from '@internationalized/date'
import type { DateValue } from '@internationalized/date'
import { intlLocale } from '~/i18n'
// Celle du projet, pas celle de VueUse : elle ne change qu'au changement de jour.
import { useNow } from '~/composables/useNow'
import type { Month, Period } from '~/utils/period'

const { t, locale } = useI18n()
const mail = useMailStore()
const now = useNow()

const number = (n: number) => new Intl.NumberFormat(intlLocale()).format(n)
const lines = (n: number) => countLabel(n, mail.prefs.mode)
const countOf = (month: Month) => mail.months.find(m => sameMonth(m, month))?.count ?? 0

function chipClass(on: boolean) {
  return [
    'flex h-7 items-center gap-1 rounded-md px-2.5 text-xs font-medium whitespace-nowrap transition-colors disabled:cursor-default disabled:opacity-40',
    on ? 'bg-default text-highlighted shadow-xs' : 'text-toned enabled:hover:text-highlighted',
  ]
}

const chips = computed(() => shownMonths(now.value).map((month, i, all) => ({
  ...month,
  key: `${month.year}-${month.month}`,
  label: monthLabel(month, 'short'),
  tip: `${monthLabel(month, 'title')} · ${lines(countOf(month))}`,
  empty: countOf(month) === 0,
  on: mail.period.kind === 'month' && sameMonth(mail.period, month),
  // Devant le premier mois d'une année passée.
  yearMark: month.year !== now.value.getFullYear() && all[i - 1]?.year !== month.year ? month.year : null,
})))

const olderItems = computed<DropdownMenuItem[]>(() => olderMonths(mail.months, now.value).map(({ year, months }) => ({
  label: String(year),
  children: [
    [{ label: t('list.period.wholeYear', { year }), onSelect: () => void mail.setPeriod({ kind: 'year', year }) }],
    months.map(m => ({ label: monthLabel(m, 'title'), count: m.count, onSelect: () => void mail.setPeriod({ kind: 'month', year: m.year, month: m.month }) })),
  ],
})))

/** Une année, ou un mois absent de la barre : affiché sur le menu des périodes plus anciennes. */
const olderShown = computed(() => {
  const shown = mail.period
  if (shown.kind === 'year') return String(shown.year)
  if (shown.kind === 'month' && !chips.value.some(c => c.on)) return monthLabel(shown, 'title')
  return null
})

const oldestStart = computed(() => {
  const oldest = mail.months.at(-1)
  return oldest ? new Date(oldest.year, oldest.month - 1, 1).getTime() / 1000 : null
})
/** Rien avant le plus ancien message : la flèche s'arrête. */
const previous = computed(() => {
  const since = periodBounds(mail.period, now.value).since
  if (since === null || oldestStart.value === null || since <= oldestStart.value) return null
  return olderPeriod(mail.period, now.value)
})
const next = computed(() => newerPeriod(mail.period, now.value))

const summary = computed(() => `${lines(mail.total)} · ${periodSpan(mail.period, now.value)}`)

// Plage personnalisée
type DateRange = { start: DateValue | undefined, end: DateValue | undefined }

const rangeOpen = ref(false)
const range = shallowRef<DateRange | null>(null)
const rangeCount = ref<number | null>(null)
const rangeShown = computed(() => mail.period.kind === 'range' || mail.period.kind === 'all')
// Suit `now` : après minuit, le nouveau jour devient sélectionnable.
const maxDay = computed(() => new CalendarDate(now.value.getFullYear(), now.value.getMonth() + 1, now.value.getDate()))

function calendarDay(day: string) {
  const [year, month, date] = day.split('-').map(Number)
  return new CalendarDate(year!, month!, date!)
}

// À l'ouverture, le calendrier part de la période affichée.
watch(rangeOpen, (open) => {
  if (!open) return
  const days = periodDays(mail.period, now.value)
  range.value = days ? { start: calendarDay(days.from), end: calendarDay(days.to) } : null
})

const picked = computed<Period | null>(() => {
  const { start, end } = range.value ?? {}
  return start && end ? { kind: 'range', from: start.toString(), to: end.toString() } : null
})

watch(picked, async (shown) => {
  rangeCount.value = null
  if (!shown) return
  const n = await mail.countPeriod(shown).catch(() => null)
  if (picked.value === shown) rangeCount.value = n
})

const presets = computed<{ label: string, period: Period }[]>(() => {
  const n = now.value
  const back = (months: number): Period => ({ kind: 'range', from: dayKey(monthsBefore(n, months)), to: dayKey(n) })
  return [
    { label: t('list.period.last3'), period: back(3) },
    { label: t('list.period.last6'), period: back(6) },
    { label: t('list.period.thisYear'), period: { kind: 'year', year: n.getFullYear() } },
    { label: String(n.getFullYear() - 1), period: { kind: 'year', year: n.getFullYear() - 1 } },
    { label: t('list.period.all'), period: { kind: 'all' } },
  ]
})

function show(shown: Period) {
  rangeOpen.value = false
  void mail.setPeriod(shown)
}
</script>

<template>
  <nav
    v-if="mail.hasAccounts && mail.periodApplies"
    :aria-label="t('list.period.label')"
    class="flex h-12 shrink-0 items-center gap-3 border-t border-default bg-default px-5"
  >
    <div class="flex gap-0.5">
      <UTooltip :text="t('list.period.previous')">
        <button
          type="button"
          class="flex size-7 items-center justify-center rounded-md text-toned enabled:hover:bg-elevated enabled:hover:text-highlighted disabled:opacity-40"
          :aria-label="t('list.period.previous')"
          :disabled="!previous"
          @click="previous && mail.setPeriod(previous)"
        >
          <UIcon
            name="i-lucide-chevron-left"
            class="size-4"
          />
        </button>
      </UTooltip>
      <UTooltip :text="t('list.period.next')">
        <button
          type="button"
          class="flex size-7 items-center justify-center rounded-md text-toned enabled:hover:bg-elevated enabled:hover:text-highlighted disabled:opacity-40"
          :aria-label="t('list.period.next')"
          :disabled="!next"
          @click="next && mail.setPeriod(next)"
        >
          <UIcon
            name="i-lucide-chevron-right"
            class="size-4"
          />
        </button>
      </UTooltip>
    </div>

    <div class="flex min-w-0 items-center gap-0.5 overflow-x-auto rounded-lg bg-elevated p-0.5">
      <template v-if="olderItems.length">
        <UDropdownMenu
          :items="olderItems"
          :content="{ side: 'top', align: 'start' }"
        >
          <button
            type="button"
            :class="chipClass(olderShown !== null)"
            :aria-pressed="olderShown !== null"
          >
            {{ olderShown ?? t('list.period.older') }}
            <UIcon
              name="i-lucide-chevron-down"
              class="size-3.5"
            />
          </button>
          <template #item-trailing="{ item }">
            <span
              v-if="'count' in item"
              class="text-xs text-dimmed tabular-nums"
            >{{ number(item.count) }}</span>
          </template>
        </UDropdownMenu>
        <span class="mx-1 h-4 w-px shrink-0 bg-accented" />
      </template>

      <template
        v-for="chip in chips"
        :key="chip.key"
      >
        <span
          v-if="chip.yearMark"
          class="px-1.5 text-[11px] text-muted"
        >{{ chip.yearMark }}</span>
        <UTooltip :text="chip.tip">
          <button
            type="button"
            :class="chipClass(chip.on)"
            :aria-pressed="chip.on"
            :disabled="chip.empty && !chip.on"
            @click="mail.setPeriod({ kind: 'month', year: chip.year, month: chip.month })"
          >
            {{ chip.label }}
          </button>
        </UTooltip>
      </template>

      <span class="mx-1 h-4 w-px shrink-0 bg-accented" />
      <button
        type="button"
        :class="chipClass(mail.period.kind === 'recent')"
        :aria-pressed="mail.period.kind === 'recent'"
        @click="mail.setPeriod({ kind: 'recent' })"
      >
        {{ t('list.period.recent') }}
      </button>
    </div>

    <span class="ml-auto shrink-0 truncate text-xs text-muted tabular-nums">{{ summary }}</span>

    <UPopover
      v-model:open="rangeOpen"
      :content="{ side: 'top', align: 'end', sideOffset: 8 }"
    >
      <UButton
        :label="rangeShown ? capitalize(periodSpan(mail.period, now)) : t('list.period.range')"
        icon="i-lucide-calendar"
        color="neutral"
        :variant="rangeShown ? 'soft' : 'outline'"
        class="shrink-0"
      />

      <template #content>
        <div class="flex flex-col">
          <div class="flex">
            <div class="flex w-44 shrink-0 flex-col gap-0.5 border-r border-muted p-2">
              <p class="px-2 pt-1 pb-1.5 text-xs font-semibold text-muted">
                {{ t('list.period.shortcuts') }}
              </p>
              <button
                v-for="preset in presets"
                :key="preset.label"
                type="button"
                class="rounded-md px-2 py-1.5 text-left text-sm hover:bg-elevated"
                @click="show(preset.period)"
              >
                {{ preset.label }}
              </button>
            </div>
            <UCalendar
              v-model="range"
              range
              :number-of-months="2"
              :max-value="maxDay"
              :week-starts-on="locale === 'fr' ? 1 : 0"
              class="p-3"
            />
          </div>
          <div class="flex items-center gap-2 border-t border-muted px-4 py-3 text-sm">
            <span class="text-muted">
              <template v-if="picked">{{ capitalize(periodSpan(picked, now)) }}<template v-if="rangeCount !== null"> · {{ lines(rangeCount) }}</template></template>
              <template v-else>{{ t('list.period.pick') }}</template>
            </span>
            <UButton
              class="ml-auto"
              :label="t('list.period.cancel')"
              color="neutral"
              variant="ghost"
              @click="rangeOpen = false"
            />
            <UButton
              :label="t('list.period.show')"
              :disabled="!picked"
              @click="picked && show(picked)"
            />
          </div>
        </div>
      </template>
    </UPopover>
  </nav>
</template>

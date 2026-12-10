import { computed, reactive, watch } from 'vue'

/** Images distantes encore bloquées d'un message : son total, moins celles chargées une à une dans chacun de ses documents (corps, citation, signature). Un document recréé avec un autre HTML retrouve ses emplacements : son compte repart de zéro. */
export function useBlockedImages(total: () => number, documents: () => Record<string, string | null | undefined>) {
  const counts = reactive<Record<string, number>>({})
  const shown: Record<string, string | null | undefined> = {}
  watch(documents, (now) => {
    for (const [part, html] of Object.entries(now)) {
      if (shown[part] !== html) counts[part] = 0
      shown[part] = html
    }
  }, { immediate: true })
  const blocked = computed(() => Math.max(0, total() - Object.values(counts).reduce((a, b) => a + b, 0)))
  function loaded(part: string) {
    counts[part] = (counts[part] ?? 0) + 1
  }
  return { blocked, loaded }
}

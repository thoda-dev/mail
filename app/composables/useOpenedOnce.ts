import { ref, watch } from 'vue'

/** Vrai dès qu'une partie repliable a été ouverte une fois : son contenu reste alors monté, et la replier ne défait pas ce qu'on y a fait (images chargées une à une). */
export function useOpenedOnce(open: () => boolean) {
  const opened = ref(open())
  watch(open, (now) => {
    if (now) opened.value = true
  })
  return opened
}

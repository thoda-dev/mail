const plural = (n: number, word: string) => `${n} ${word}${n > 1 ? 's' : ''}`

/** Libellé du bandeau des contenus distants bloqués : images et fonds. */
export function blockedLabel(images: number, backgrounds: number) {
  const several = images + backgrounds > 1
  const blocked = `distant${several ? 's' : ''} bloqué${several ? 's' : ''}`
  const what = images && backgrounds
    ? `${plural(images, 'image')} et ${plural(backgrounds, 'fond')} ${blocked}`
    : images
      ? `${plural(images, 'image')} ${several ? 'distantes bloquées' : 'distante bloquée'}`
      : `${plural(backgrounds, 'fond')} ${blocked}`
  return `${what} — aucun pixel de suivi chargé`
}

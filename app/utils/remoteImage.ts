/** Charge l'image d'un emplacement d'image distante bloquée (`data-thoda-src`, posé par l'assainissement) et la met à sa place. `fetchImage` la renvoie en URL de données, seule source que la CSP du message accepte. `stillShown` dit si le document de l'emplacement est encore celui affiché. Renvoie `true` si l'image est affichée. */
export async function loadPlaceholder(placeholder: HTMLElement, fetchImage: (url: string) => Promise<string>, stillShown: () => boolean = () => true) {
  const url = placeholder.dataset.thodaSrc
  if (!url || placeholder.hasAttribute('data-thoda-loading')) return false
  placeholder.setAttribute('data-thoda-loading', '')
  try {
    const src = await fetchImage(url)
    // Document remplacé pendant le chargement (changement de mode…) : cet emplacement n'est plus affiché.
    if (!stillShown() || !placeholder.isConnected) return false
    const img = placeholder.ownerDocument.createElement('img')
    img.setAttribute('src', src)
    // L'image retrouve ses attributs d'origine : même taille, même mise en page.
    const { thodaAlt: alt, thodaWidth: width, thodaHeight: height, thodaStyle: style, thodaClass: className } = placeholder.dataset
    const kept = { alt, width, height, style, class: className }
    for (const [name, value] of Object.entries(kept)) {
      if (value) img.setAttribute(name, value)
    }
    placeholder.replaceWith(img)
    return true
  }
  catch (e) {
    placeholder.removeAttribute('data-thoda-loading')
    placeholder.title = e instanceof Error ? e.message : String(e)
    return false
  }
}

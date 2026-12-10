/** Relaie les touches pressées dans un document (celui d'un message, dans son iframe) vers l'appli : sinon Échap, ⌘K… ne fonctionnent plus dès qu'on a cliqué dans un message. */
export function relayKeys(from: Document, to: Document) {
  from.addEventListener('keydown', (event) => {
    const relayed = new KeyboardEvent('keydown', {
      key: event.key,
      code: event.code,
      metaKey: event.metaKey,
      ctrlKey: event.ctrlKey,
      shiftKey: event.shiftKey,
      altKey: event.altKey,
      repeat: event.repeat,
      bubbles: true,
      cancelable: true,
    })
    if (!to.dispatchEvent(relayed)) event.preventDefault()
  })
}

const keys = new WeakMap<object, number>()
let last = 0

/** Clé propre à un objet, pour recréer un composant quand l'objet qu'il affiche est remplacé par un autre. */
export function objectKey(object: object): number {
  let key = keys.get(object)
  if (key === undefined) keys.set(object, (key = ++last))
  return key
}

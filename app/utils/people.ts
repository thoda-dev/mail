import type { Address_Serialize } from '~/bindings'

/** Personnes d'un message à proposer au carnet : l'expéditeur puis les destinataires, sans mes adresses (`mine`, en minuscules), sans doublon ni contact déjà enregistré. */
export function peopleToSave(message: { from: Address_Serialize, to: Address_Serialize[], cc: Address_Serialize[] }, mine: Set<string>, saved: (email: string) => boolean): Address_Serialize[] {
  const seen = new Set<string>()
  return [message.from, ...message.to, ...message.cc].filter((person) => {
    const email = person.email.trim().toLowerCase()
    if (seen.has(email) || mine.has(email) || saved(email)) return false
    seen.add(email)
    return true
  })
}

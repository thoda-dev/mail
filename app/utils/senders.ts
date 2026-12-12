import type { AccountAddress_Serialize, Account_Serialize } from '~/bindings'

/** Valeur du menu « De » : le compte et l'adresse d'envoi (vide pour la principale). */
export function senderValue(accountId: number, from: string | null): string {
  return `${accountId}|${from ?? ''}`
}

export function parseSenderValue(value: string): { accountId: number, from: string | null } {
  const [id = '', from = ''] = value.split('|')
  return { accountId: Number(id), from: from || null }
}

/** Choix du menu « De » : chaque compte, sa principale puis ses adresses d'envoi. */
export function senderOptions(accounts: Account_Serialize[], addresses: AccountAddress_Serialize[]): { label: string, value: string }[] {
  return accounts.flatMap(account => [
    { label: `${account.label} — ${account.email}`, value: senderValue(account.id, null) },
    ...addresses
      .filter(a => a.accountId === account.id)
      .map(a => ({ label: `${account.label} — ${a.email}`, value: senderValue(account.id, a.email) })),
  ])
}

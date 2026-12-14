import { t } from '~/i18n'

/** Noms donnés en français aux dossiers spéciaux par la synchro (`label` dans `crates/thoda-imap/src/folders.rs`), avec leur rôle. Une `Map` : un dossier nommé `constructor` ou `__proto__` n'y trouve rien. */
const SPECIAL = new Map<string, 'sent' | 'drafts' | 'trash' | 'junk' | 'archive' | 'all'>([
  ['Envoyés', 'sent'],
  ['Brouillons', 'drafts'],
  ['Corbeille', 'trash'],
  ['Spam', 'junk'],
  ['Archives', 'archive'],
  ['Tous les messages', 'all'],
])

/** Badge d'un dossier dans la langue de l'interface : traduit pour un dossier spécial, tel quel sinon. */
export function folderLabel(name: string): string {
  const role = SPECIAL.get(name)
  return role ? t(`common.folderBadges.${role}`) : name
}

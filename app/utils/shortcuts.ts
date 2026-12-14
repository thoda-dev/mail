import { t } from '~/i18n'

/** Raccourcis clavier de l'appli, pour la fenêtre d'aide. Les touches sont celles de `UKbd`. Une fonction : les libellés suivent la langue. */
export function shortcuts(): { title: string, items: { keys: string[], label: string }[] }[] {
  return [
    {
      title: t('app.shortcuts.general.title'),
      items: [
        { keys: ['meta', 'K'], label: t('app.shortcuts.general.palette') },
        { keys: ['/'], label: t('app.shortcuts.general.search') },
        { keys: ['?'], label: t('app.shortcuts.general.help') },
        { keys: ['escape'], label: t('app.shortcuts.general.escape') },
      ],
    },
    {
      title: t('app.shortcuts.list.title'),
      items: [
        { keys: ['J'], label: t('app.shortcuts.list.next') },
        { keys: ['K'], label: t('app.shortcuts.list.previous') },
        { keys: ['1', '…', '9'], label: t('app.shortcuts.list.group') },
        { keys: ['0'], label: t('app.shortcuts.list.all') },
      ],
    },
    {
      title: t('app.shortcuts.mails.title'),
      items: [
        { keys: ['C'], label: t('app.shortcuts.mails.compose') },
        { keys: ['R'], label: t('app.shortcuts.mails.reply') },
        { keys: ['E'], label: t('app.shortcuts.mails.archive') },
        { keys: ['F'], label: t('app.shortcuts.mails.forward') },
        { keys: ['#'], label: t('app.shortcuts.mails.delete') },
        { keys: ['U'], label: t('app.shortcuts.mails.unread') },
        { keys: ['meta', 'enter'], label: t('app.shortcuts.mails.send') },
      ],
    },
  ]
}

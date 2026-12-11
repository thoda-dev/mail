/** Raccourcis clavier de l'appli, pour la fenêtre d'aide. Les touches sont celles de `UKbd`. */
export const SHORTCUTS: { title: string, items: { keys: string[], label: string }[] }[] = [
  {
    title: 'Général',
    items: [
      { keys: ['meta', 'K'], label: 'Palette de commandes' },
      { keys: ['/'], label: 'Rechercher un mail' },
      { keys: ['?'], label: 'Cette aide' },
      { keys: ['escape'], label: 'Fermer la lecture ou la rédaction' },
    ],
  },
  {
    title: 'Liste',
    items: [
      { keys: ['J'], label: 'Fil suivant' },
      { keys: ['K'], label: 'Fil précédent' },
      { keys: ['1', '…', '9'], label: 'Afficher un groupe de comptes' },
      { keys: ['0'], label: 'Afficher tous les comptes' },
    ],
  },
  {
    title: 'Mails',
    items: [
      { keys: ['C'], label: 'Nouveau message' },
      { keys: ['R'], label: 'Répondre dans le fil ouvert' },
      { keys: ['E'], label: 'Archiver le fil ouvert' },
      { keys: ['meta', 'enter'], label: 'Envoyer' },
    ],
  },
]

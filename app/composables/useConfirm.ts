import ConfirmDialog from '~/components/ConfirmDialog.vue'

type ConfirmProps = { title: string, description: string, confirmLabel: string, color?: 'primary' | 'error' }

/** Une seule fenêtre pour toute l'appli : chaque carte de message en créerait une sinon, jamais libérée. */
let dialog: { open: (props: ConfirmProps) => PromiseLike<unknown>, close: (value?: unknown) => void } | undefined
/** Demande affichée (0 : aucune). Une demande annulée qui se termine après l'ouverture de la suivante ne doit pas l'effacer. */
let shown = 0
let asked = 0

/** Demande confirmation dans une fenêtre. Résout `true` si l'utilisateur confirme. Une nouvelle demande annule celle encore affichée : confirmer l'une ne doit pas autoriser l'autre. */
export function useConfirm() {
  dialog ??= useOverlay().create(ConfirmDialog)
  const shared = dialog
  return async (props: ConfirmProps) => {
    if (shown) shared.close(false)
    const id = ++asked
    shown = id
    const answer = shared.open(props)
    try {
      return (await answer) === true
    }
    finally {
      if (shown === id) shown = 0
    }
  }
}

export const DRAWER_MIN = 380
/** La liste garde au moins cette largeur à côté du drawer en superposition, pour pouvoir cliquer à côté. */
export const LIST_MIN = 320
/** Largeur minimale de la liste à côté du drawer épinglé : expéditeur, objet et date restent lisibles. */
export const LIST_MIN_DOCKED = 520
export const DRAWER_DEFAULT = 560

/** Largeur affichée du drawer : celle choisie, bornée par la place disponible. */
export function drawerWidth(preferred: number, available: number, listMin = LIST_MIN) {
  const max = Math.max(DRAWER_MIN, available - listMin)
  return Math.round(Math.min(max, Math.max(DRAWER_MIN, preferred)))
}

/** Le drawer épinglé tient à côté de la liste ; sinon il s'affiche en superposition. */
export function canDock(available: number) {
  return available >= DRAWER_MIN + LIST_MIN_DOCKED
}

/** Échap ferme la lecture, sauf s'il est déjà pris ou tapé dans un champ, une fenêtre ou un menu. Relayé depuis un message HTML, il vise le document lui-même. */
export function escapeClosesReading(event: KeyboardEvent): boolean {
  if (event.key !== 'Escape' || event.defaultPrevented) return false
  const target = event.target
  return !(target instanceof Element && target.closest('input, textarea, [contenteditable="true"], [role="dialog"], [role="menu"]'))
}

import { describe, expect, it } from 'vitest'
import { insertImage, keptAttachments, pastedIn, removeImage, swapImage, toBase64 } from '../app/utils/pastedImages'

describe('images collées dans le texte', () => {
  it('s’insèrent au curseur, sur leur propre ligne', () => {
    expect(insertImage('Avant\nAprès', 6, 6, 'capture', 'image-1.png')).toEqual({ body: 'Avant\n![capture](cid:image-1.png)\nAprès', cursor: 34 })
    expect(insertImage('Avant Après', 5, 6, 'capture', 'image-1.png').body).toBe('Avant\n![capture](cid:image-1.png)\nAprès')
    expect(insertImage('', 0, 0, 'capture', 'image-1.png').body).toBe('![capture](cid:image-1.png)\n')
  })

  it('se reconnaissent et se retirent du texte', () => {
    const body = 'Avant\n![capture](cid:image-1.png)\nAprès'
    expect(pastedIn(body, 'image-1.png')).toBe(true)
    expect(pastedIn(body, 'image-2.png')).toBe(false)
    expect(pastedIn('![x](cid:image-1.png "Capture")', 'image-1.png'), 'avec un titre').toBe(true)
    expect(pastedIn('![x](<cid:image-1.png>)', 'image-1.png'), 'entre chevrons').toBe(true)
    expect(pastedIn('![x][c]\n\n[c]: cid:image-1.png', 'image-1.png'), 'par référence').toBe(true)
    expect(removeImage(body, 'image-1.png')).toBe('Avant\nAprès')
    expect(removeImage('Voir ![x](cid:image-1.png) ici', 'image-1.png')).toBe('Voir  ici')
    expect(removeImage('Avant\n![x](<cid:image-1.png> "Capture")\nAprès', 'image-1.png')).toBe('Avant\nAprès')
    const sized = 'Avant\n<img src="cid:image-1.png" alt="x" width="320">\nAprès <img src="cid:image-1.png" alt="x" width="80"> fin'
    expect(pastedIn(sized, 'image-1.png')).toBe(true)
    expect(removeImage(sized, 'image-1.png')).toBe('Avant\nAprès  fin')
    expect(removeImage('Avant\n\n<img src="cid:image-1.png" alt="x" width="120">\\\nsuite', 'image-1.png'), 'avec le retour à la ligne écrit pour elle').toBe('Avant\n\nsuite')
    const byReference = 'Avant\n![capture][c]\nAprès ![c] et ![c][]\n\n[C]: <cid:image-1.png> "Capture"\n'
    expect(removeImage(byReference, 'image-1.png')).toBe('Avant\nAprès  et \n\n')
    expect(pastedIn(removeImage(byReference, 'image-1.png'), 'image-1.png')).toBe(false)
    expect(removeImage('Lien [x](cid:image-1.png)', 'image-1.png'), 'pas une image : laissé, le fichier reste joint').toBe('Lien [x](cid:image-1.png)')
    expect(removeImage('![capture][c] et [lien][c]\n\n[c]: cid:image-1.png', 'image-1.png'), 'définition encore utilisée par un lien : gardée').toBe(' et [lien][c]\n\n[c]: cid:image-1.png')
  })

  it('se reconnaissent et se retirent aussi écrites avec des échappements Markdown', () => {
    expect(pastedIn('![image](cid:image-123\\.png)', 'image-123.png'), 'nom échappé').toBe(true)
    expect(removeImage('Avant\n![image](cid:image-123\\.png)\nAprès', 'image-123.png')).toBe('Avant\nAprès')
    expect(removeImage('Avant\n![a\\]b](cid:image-1.png)\nAprès', 'image-1.png'), 'texte échappé').toBe('Avant\nAprès')
    expect(removeImage('Avant\n![x](cid:image-1.png "titre \\"cité\\"")\nAprès', 'image-1.png'), 'titre échappé').toBe('Avant\nAprès')
  })

  it('une place réservée redimensionnée prend l’image à sa largeur', () => {
    const body = 'Avant\n<img src="cid:pasting-1" alt="…" width="80">\nAprès'
    expect(swapImage(body, 'pasting-1', 'capture "1"', 'image-1.png')).toEqual({ body: 'Avant\n<img src="cid:image-1.png" alt="capture &quot;1&quot;" width="80">\nAprès', at: 6, delta: 22 })
  })

  it('une image collée retirée du texte ne part pas ; une pièce jointe choisie reste, quel que soit son nom', () => {
    const files = [{ name: 'image-0123456789ab.png', pasted: true }, { name: 'image-ba9876543210.png', pasted: true }, { name: 'image-0123456789ff.png' }]
    expect(keptAttachments('![x](cid:image-0123456789ab.png)', files).map(f => f.name)).toEqual(['image-0123456789ab.png', 'image-0123456789ff.png'])
  })

  it('l’image remplace la place réservée au collage, où qu’elle soit passée', () => {
    expect(swapImage('Début ajouté\n![…](cid:pasting-1)\nFin', 'pasting-1', 'capture', 'image-1.png')).toEqual({ body: 'Début ajouté\n![capture](cid:image-1.png)\nFin', at: 13, delta: 8 })
    expect(swapImage('Place effacée', 'pasting-1', 'capture', 'image-1.png')).toBeNull()
  })

  it('partent en base64', () => {
    expect(toBase64(new Uint8Array([0x89, 0x50, 0x4E, 0x47]))).toBe('iVBORw==')
  })
})

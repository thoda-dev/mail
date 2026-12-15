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

  it('un identifiant de référence avec des accents graves n’est pas du code : l’image et sa définition partent ensemble', () => {
    expect(removeImage('Avant\n![capture][`photo`]\nAprès ![`photo`]\n\n[`photo`]: cid:image-1.png', 'image-1.png')).toBe('Avant\nAprès \n\n')
    expect(removeImage('![x][`photo`] et [lien][`photo`]\n\n[`photo`]: cid:image-1.png', 'image-1.png'), 'encore utilisée par un lien').toBe(' et [lien][`photo`]\n\n[`photo`]: cid:image-1.png')
    expect(removeImage('Voir [`<img src="cid:image-1.png" alt="x" width="80">`]', 'image-1.png'), 'du code entre crochets reste du code').toBe('Voir [`<img src="cid:image-1.png" alt="x" width="80">`]')
  })

  it('se reconnaissent et se retirent aussi écrites avec des échappements Markdown', () => {
    expect(pastedIn('![image](cid:image-123\\.png)', 'image-123.png'), 'nom échappé').toBe(true)
    expect(removeImage('Avant\n![image](cid:image-123\\.png)\nAprès', 'image-123.png')).toBe('Avant\nAprès')
    expect(removeImage('Avant\n![a\\]b](cid:image-1.png)\nAprès', 'image-1.png'), 'texte échappé').toBe('Avant\nAprès')
    expect(removeImage('Avant\n![x](cid:image-1.png "titre \\"cité\\"")\nAprès', 'image-1.png'), 'titre échappé').toBe('Avant\nAprès')
  })

  it('se reconnaissent aussi écrites avec une entité', () => {
    expect(pastedIn('![x](cid:image-0123456789ab&#46;png)', 'image-0123456789ab.png')).toBe(true)
    expect(pastedIn('![x](cid:image-0123456789ab&period;png)', 'image-0123456789ab.png')).toBe(true)
    expect(pastedIn('![x](cid:image-0123456789ab&#x2E;png)', 'image-0123456789ab.png')).toBe(true)
    expect(pastedIn('![x](cid:image-0123456789ab&#47;png)', 'image-0123456789ab.png'), 'une autre lettre').toBe(false)
    expect(pastedIn('![x](cid&#58;image-1.png)', 'image-1.png'), 'préfixe').toBe(true)
    expect(pastedIn('![x](cid&colon;image-1.png)', 'image-1.png'), 'préfixe nommé').toBe(true)
    expect(pastedIn('![x](&#99;id:image-1.png)', 'image-1.png'), 'préfixe, une lettre').toBe(true)
  })

  it('se retirent aussi écrites avec une entité', () => {
    for (const written of ['&#46;', '&#x2E;', '&#X2e;', '&#0046;', '&period;']) {
      expect(removeImage(`Avant\n![x](cid:image-1${written}png)\nAprès`, 'image-1.png'), written).toBe('Avant\nAprès')
    }
    expect(removeImage('![x][c] fin\n\n[c]: cid:image&#45;1.png', 'image-1.png'), 'par référence').toBe(' fin\n\n')
    expect(removeImage('Avant\n![x](cid&colon;image-1.png)\nAprès', 'image-1.png'), 'préfixe').toBe('Avant\nAprès')
    expect(removeImage('![x][c] fin\n\n[c]: cid&#58;image-1.png', 'image-1.png'), 'préfixe, par référence').toBe(' fin\n\n')
    expect(removeImage('Avant\n<img src="cid&#x3A;image-1.png" alt="x" width="80">\nAprès', 'image-1.png'), 'préfixe, à sa largeur').toBe('Avant\nAprès')
    expect(removeImage('Avant\n<img src="cid:image-1&#46;png" alt="x" width="80">\nAprès', 'image-1.png'), 'à sa largeur').toBe('Avant\nAprès')
    expect(removeImage('Voir `![x](cid:image-1&#46;png)`', 'image-1.png'), 'en code : laissée').toBe('Voir `![x](cid:image-1&#46;png)`')
  })

  it('le code et les citations restent tels quels : seule l’image affichée part', () => {
    const body = 'Voir `![x](cid:image-1.png)` ici\n\n```\n![x](cid:image-1.png)\n```\n\n> ![x](cid:image-1.png)\n\n![x](cid:image-1.png)\nFin'
    const removed = removeImage(body, 'image-1.png')
    expect(removed).toBe('Voir `![x](cid:image-1.png)` ici\n\n```\n![x](cid:image-1.png)\n```\n\n> ![x](cid:image-1.png)\n\nFin')
    expect(pastedIn(removed, 'image-1.png'), 'encore cité : le fichier reste joint').toBe(true)
  })

  it('des accents graves sur plusieurs paragraphes, autour d’une citation, ne sont pas du code : le texte revient intact', () => {
    expect(removeImage('`avant\n\n> cité\n\naprès`\n\n![x](cid:a.png)', 'a.png')).toBe('`avant\n\n> cité\n\naprès`\n\n')
    expect(removeImage('`avant\n> cité\nfin`\n\n![x](cid:a.png)', 'a.png'), 'repère dans un repère').toBe('`avant\n> cité\nfin`\n\n')
  })

  it('un bloc de code ne se ferme que sur des accents graves seuls, au moins autant qu’à l’ouverture', () => {
    const body = '```\na\n```~\n![x](cid:a.png)\n``\n````\n\n![x](cid:a.png)\nFin'
    expect(removeImage(body, 'a.png')).toBe('```\na\n```~\n![x](cid:a.png)\n``\n````\n\nFin')
  })

  it('un bloc de code vide, refermé à la ligne suivante, laisse retirer l’image qui suit', () => {
    expect(removeImage('```\n```\n![x](cid:a.png)\nFin', 'a.png')).toBe('```\n```\nFin')
  })

  it('un bloc de code dans une liste se referme dans la liste : l’image qui suit la liste se retire', () => {
    const body = '- étape\n  ```\n  ![x](cid:a.png)\n  ```\n\n![x](cid:a.png)\nFin'
    expect(removeImage(body, 'a.png')).toBe('- étape\n  ```\n  ![x](cid:a.png)\n  ```\n\nFin')
    expect(removeImage('1. ```\n   code\n   ```\n\n![x](cid:a.png)\nFin', 'a.png')).toBe('1. ```\n   code\n   ```\n\nFin')
  })

  it('un bloc de code non refermé dans une liste se termine avec elle : l’image qui suit se retire', () => {
    expect(removeImage('- ~~~\n  code\n\n![x](cid:a.png)\nFin', 'a.png')).toBe('- ~~~\n  code\n\nFin')
    expect(removeImage('- ~~~\n  code\n- ![x](cid:a.png)\nFin', 'a.png'), 'un nouvel élément le termine aussi').toBe('- ~~~\n  code\n- \nFin')
    expect(removeImage('- ~~~\n  - ![x](cid:a.png)\n  ~~~\n![x](cid:a.png)', 'a.png'), 'une puce plus à droite reste du code').toBe('- ~~~\n  - ![x](cid:a.png)\n  ~~~\n')
    expect(removeImage('- étape\n\n  ```\n  code\n\n![x](cid:a.png)\nFin', 'a.png')).toBe('- étape\n\n  ```\n  code\n\nFin')
    expect(removeImage('  ```\ncode\n![x](cid:a.png)\n  ```\n![x](cid:a.png)', 'a.png'), 'hors liste, le retrait ne compte pas').toBe('  ```\ncode\n![x](cid:a.png)\n  ```\n')
  })

  it('des accents graves dans un bloc HTML n’ouvrent pas de code : l’image qui suit se retire', () => {
    expect(removeImage('<pre>\n```\n</pre>\n\n![x](cid:a.png)', 'a.png')).toBe('<pre>\n```\n</pre>\n\n')
    expect(removeImage('<div>\n```\n</div>\n\n![x](cid:a.png)', 'a.png'), 'bloc fini par une ligne vide').toBe('<div>\n```\n</div>\n\n')
    expect(removeImage('<!--\n```\n-->\n![x](cid:a.png)', 'a.png'), 'commentaire').toBe('<!--\n```\n-->\n')
    expect(removeImage('<span>\n```\n\n![x](cid:a.png)', 'a.png'), 'balise seule sur sa ligne').toBe('<span>\n```\n\n')
    expect(removeImage('- <pre>\n  ```\n  </pre>\n\n![x](cid:a.png)', 'a.png'), 'dans une liste').toBe('- <pre>\n  ```\n  </pre>\n\n')
  })

  it('une balise seule ne coupe pas un paragraphe : les accents graves qui suivent ouvrent du code', () => {
    expect(removeImage('texte\n<span>\n```\n![x](cid:a.png)', 'a.png')).toBe('texte\n<span>\n```\n![x](cid:a.png)')
  })

  it('du code en ligne ne traverse pas un bloc Markdown : l’image qui suit un titre, une liste ou une règle se retire', () => {
    expect(removeImage('`début\n# Titre\n![x](cid:a.png)\nfin`', 'a.png')).toBe('`début\n# Titre\nfin`')
    expect(removeImage('`début\n- point\n![x](cid:a.png)\nfin`', 'a.png'), 'liste').toBe('`début\n- point\nfin`')
    expect(removeImage('`début\n***\n![x](cid:a.png)\nfin`', 'a.png'), 'règle').toBe('`début\n***\nfin`')
    expect(removeImage('`début\n<div>\n\n![x](cid:a.png)\nfin`', 'a.png'), 'bloc HTML').toBe('`début\n<div>\n\nfin`')
    expect(removeImage('`début\n![x](cid:a.png)\nfin`', 'a.png'), 'dans le même paragraphe : du code').toBe('`début\n![x](cid:a.png)\nfin`')
  })

  it('un accent grave dans le titre ou la destination d’une image n’ouvre pas de code : les images se retirent', () => {
    expect(removeImage('![x](cid:a.png "`titre") ![y](cid:a.png) `fin', 'a.png')).toBe('  `fin')
    expect(removeImage('[lien](https://exemple.fr/`a) ![y](cid:a.png) `fin', 'a.png'), 'destination d’un lien').toBe('[lien](https://exemple.fr/`a)  `fin')
    expect(removeImage('![x][c] `fin\n\n[c]: cid:a.png "`titre"', 'a.png'), 'titre d’une définition').toBe(' `fin\n\n')
    expect(removeImage('[pas `un lien](https://exemple.fr) ![y](cid:a.png)`', 'a.png'), 'du code ouvert avant reste du code').toBe('[pas `un lien](https://exemple.fr) ![y](cid:a.png)`')
  })

  it('des accents graves échappés ne sont pas du code : l’image entre eux est retirée', () => {
    expect(removeImage('\\`![x](cid:a.png)\\` fin', 'a.png')).toBe('\\`\\` fin')
    expect(removeImage('\\\\`![x](cid:a.png)` fin', 'a.png'), 'antislash lui-même échappé : du code').toBe('\\\\`![x](cid:a.png)` fin')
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

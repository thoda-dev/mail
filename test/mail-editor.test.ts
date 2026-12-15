// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from 'vitest'
import { Editor } from '@tiptap/core'
import StarterKit from '@tiptap/starter-kit'
import { Markdown } from '@tiptap/markdown'
import { closeHistory } from '@tiptap/pm/history'
import { escapeText, insertPlaceholders, linkTarget, mailExtensions, mailMarkdown, quote, settlePlaceholder, starterKit, unquote } from '~/utils/mailEditor'

let editors: Editor[] = []
afterEach(() => {
  editors.forEach(e => e.destroy())
  editors = []
})

/** Comme l'éditeur de la rédaction : Markdown, StarterKit et nos extensions. */
function editor(content: string, options: Partial<Parameters<typeof mailExtensions>[0]> = {}) {
  const e = new Editor({
    extensions: [
      Markdown.configure(mailMarkdown()),
      StarterKit.configure({ ...starterKit, link: { openOnClick: false } }),
      ...mailExtensions({ preview: async () => null, submit: () => {}, paste: () => false, ...options }),
    ],
    content,
    contentType: 'markdown',
  })
  editors.push(e)
  return e
}

describe('texte', () => {
  it('échappe ce que le Markdown interpréterait, pas plus', () => {
    expect(escapeText('a < b & c > d, snake_case_name')).toBe('a < b & c > d, snake_case_name')
    expect(escapeText('<b>gras</b> &amp; _x_ *y* [z] <br/> <a@b.fr>')).toBe('<b>gras</b> \\&amp; \\_x\\_ \\*y\\* \\[z\\] \\<br/> \\<a@b.fr>')
  })

  it('un texte saisi reste lisible dans le Markdown', () => {
    const e = editor('')
    e.commands.insertContent({ type: 'text', text: 'a < b & c, snake_case et <b>pas gras</b>' })
    expect(e.getMarkdown()).toBe('a < b & c, snake_case et <b>pas gras</b>')
  })

  it('la mise en forme passe en Markdown', () => {
    const md = '# Titre\n\n**gras** *italique* ~~barré~~ [lien](https://exemple.fr)\n\n- un\n- deux\n\n1. a\n2. b'
    expect(editor(md).getMarkdown()).toBe(md)
  })
})

describe('HTML écrit à la main', () => {
  it('reste du texte, comme dans le message envoyé, et revient tel quel', () => {
    const md = 'Texte <b>pas gras</b> et <span title="a&amp;b">x</span>\n\n<div>\n**pas gras non plus**\n</div>\n\nSuite'
    const e = editor(md)
    expect(e.view.dom.querySelector('strong')).toBeNull()
    e.chain().setTextSelection(1).insertContent({ type: 'text', text: 'Note : ' }).run()
    expect(e.getMarkdown().trimEnd()).toBe(`Note : ${md}`)
  })

  it('sauf le retour à la ligne, et un <br> tapé comme du texte reste du texte', () => {
    const md = '| a |\n| --- |\n| x<br>y |'
    expect(editor(md).view.dom.querySelector('td br:not(.ProseMirror-trailingBreak)')).not.toBeNull()
    const e = editor('')
    e.commands.insertContent({ type: 'text', text: 'le <br> et <https://exemple.fr>' })
    expect(e.getMarkdown()).toBe('le \\<br> et \\<https://exemple.fr>')
  })
})

describe('début de ligne', () => {
  it.each([
    ['# titre', '\\# titre'],
    ['> abc', '\\> abc'],
    ['1. abc', '1\\. abc'],
    ['2) abc', '2\\) abc'],
    ['- abc', '\\- abc'],
    ['+ abc', '\\+ abc'],
  ])('un texte qui commence par « %s » reste un paragraphe', (text, md) => {
    const e = editor('')
    e.commands.insertContent({ type: 'text', text })
    expect(e.getMarkdown()).toBe(md)
    expect(editor(md).state.doc.child(0).type.name).toBe('paragraph')
    expect(editor(md).state.doc.child(0).textContent).toBe(text)
  })

  it.each([['    abc'], ['\tabc'], ['  \t abc']])('un paragraphe indenté (%j) ne devient pas un bloc de code, et garde son retrait', (text) => {
    const e = editor('')
    e.commands.insertContent({ type: 'text', text })
    const md = e.getMarkdown()
    expect(md).toMatch(/^\u00a0+abc$/)
    const back = editor(md).state.doc.child(0)
    expect(back.type.name).toBe('paragraph')
    expect(back.textContent).toBe(md)
  })

  it('dans une liste aussi', () => {
    const e = editor('- un')
    e.chain().setTextSelection(3).insertContent({ type: 'text', text: '    ' }).run()
    expect(editor(e.getMarkdown()).view.dom.querySelector('pre')).toBeNull()
  })

  it('après un retour à la ligne aussi, et une ligne de tirets ne fait pas un titre', () => {
    const e = editor('')
    e.commands.insertContent({ type: 'text', text: 'Titre' })
    e.commands.setHardBreak()
    e.commands.insertContent({ type: 'text', text: '---' })
    e.commands.setHardBreak()
    e.commands.insertContent({ type: 'text', text: '| --- | --- |' })
    const md = e.getMarkdown()
    const back = editor(md)
    expect(back.state.doc.childCount).toBe(1)
    expect(back.state.doc.child(0).type.name).toBe('paragraph')
    expect(back.state.doc.child(0).textContent).toBe('Titre---| --- | --- |')
  })
  it('une balise tapée en début de ligne n’ouvre pas un bloc HTML qui avalerait la suite', () => {
    const e = editor('')
    e.commands.insertContent({ type: 'text', text: '<div>' })
    e.commands.setHardBreak()
    e.commands.insertContent({ type: 'text', text: 'gras', marks: [{ type: 'bold' }] })
    const md = e.getMarkdown()
    expect(md).toBe('\\<div>  \n**gras**')
    expect(editor(md).view.dom.querySelector('strong')?.textContent).toBe('gras')
  })
})

describe('alignement et taille des images', () => {
  it('un paragraphe aligné s’écrit dans un bloc <div align>, et se relit', () => {
    const md = 'Avant\n\n<div align="center">\n\n![capture](cid:image-1.png)\n\n</div>\n\nAprès'
    const e = editor(md)
    expect(e.state.doc.child(1).attrs.textAlign).toBe('center')
    expect(e.getMarkdown().trimEnd()).toBe(md)
    e.chain().setTextSelection(2).setTextAlign('right').run()
    expect(e.getMarkdown()).toMatch(/^<div align="right">\n\nAvant\n\n<\/div>\n\n/)
  })

  it('une image redimensionnée et centrée garde sa largeur', () => {
    const md = '<div align="center">\n\n<img src="cid:image-1.png" alt="capture" width="215">\n\n</div>\n\nSuite'
    const e = editor(md)
    expect(e.state.doc.child(0).attrs.textAlign).toBe('center')
    expect(e.state.doc.child(0).child(0).attrs.width).toBe(215)
    expect(e.view.dom.querySelector<HTMLImageElement>('img.mail-image')!.style.width).toBe('215px')
    expect(e.getMarkdown().trimEnd()).toBe(md)
  })

  it('un titre aussi', () => {
    const md = '<div align="right">\n\n# Titre\n\n</div>'
    const e = editor(md)
    expect(e.state.doc.child(0).type.name).toBe('heading')
    expect(e.getMarkdown().trimEnd()).toBe(md)
  })

  it('seul un paragraphe hors liste ou tableau s’aligne : le message ne saurait pas aligner le reste', () => {
    const e = editor('- un')
    e.chain().setTextSelection(4).setTextAlign('center').run()
    expect(e.getMarkdown().trimEnd()).toBe('- un')
    expect(e.state.doc.firstChild!.firstChild!.firstChild!.attrs.textAlign).toBeNull()
  })

  it('une conversion en liste annulée rend au paragraphe son alignement', () => {
    const e = editor('<div align="center">\n\nTexte\n\n</div>')
    e.chain().setTextSelection(2).toggleBulletList().run()
    expect(e.state.doc.firstChild!.firstChild!.firstChild!.attrs.textAlign).toBeNull()
    e.commands.undo()
    expect(e.state.doc.child(0).type.name).toBe('paragraph')
    expect(e.state.doc.child(0).attrs.textAlign).toBe('center')
  })

  it('une image collée garde sa largeur, seule ou dans une ligne', () => {
    const md = '<img src="cid:image-1.png" alt="capture &quot;1&quot;" width="320">\n\nFin <img src="cid:image-2.png" alt="b" width="80"> ici'
    const e = editor(md)
    const images = e.view.dom.querySelectorAll<HTMLImageElement>('img.mail-image')
    expect(images).toHaveLength(2)
    expect(images[0]!.style.width).toBe('320px')
    expect(images[0]!.alt).toBe('capture "1"')
    expect(e.getMarkdown().trimEnd()).toBe(md)
  })

  it('une annulation après un redimensionnement rend à l’image ses proportions', () => {
    const e = editor('<img src="cid:image-1.png" alt="capture" width="200">')
    const img = e.view.dom.querySelector<HTMLImageElement>('img.mail-image')!
    // Comme pendant un glissement : la vue fixe aussi la hauteur.
    img.style.height = '150px'
    e.view.dispatch(e.state.tr.setNodeMarkup(1, undefined, { ...e.state.doc.child(0).child(0).attrs, width: 300 }))
    e.commands.undo()
    expect(img.style.width).toBe('200px')
    expect(img.style.height).toBe('')
  })

  it('redimensionnée, une image collée prend la forme <img width> ; une image distante n’a pas de largeur', () => {
    const e = editor('![capture](cid:image-1.png)\n\n![pixel](https://suivi.exemple/p.gif)')
    e.state.doc.descendants((node, pos) => {
      if (node.type.name === 'image') e.view.dispatch(e.state.tr.setNodeMarkup(pos, undefined, { ...node.attrs, width: 200 }))
    })
    expect(e.getMarkdown().trimEnd()).toBe('<img src="cid:image-1.png" alt="capture" width="200">\n\n![pixel](https://suivi.exemple/p.gif)')
  })

  it.each([['  \n'], ['\n']])('redimensionnée en tête de paragraphe avant un retour à la ligne (%j), elle reste une image, et la suite du texte aussi', (end) => {
    const e = editor(`![capture](cid:image-1.png)${end}suite`)
    e.view.dispatch(e.state.tr.setNodeMarkup(1, undefined, { ...e.state.doc.child(0).child(0).attrs, width: 120 }))
    const md = '<img src="cid:image-1.png" alt="capture" width="120">\\\nsuite'
    expect(e.getMarkdown()).toBe(md)
    const reread = editor(md)
    expect(reread.state.doc.child(0).type.name).toBe('paragraph')
    expect(reread.state.doc.child(0).child(0).attrs.width).toBe(120)
    expect(reread.getMarkdown()).toBe(md)
  })

  it.each([[' '], ['   '], ['\n'], ['\n  ']])('précédée de %j dans son paragraphe, elle reste une image avant un retour à la ligne', (prefix) => {
    const e = editor('')
    const image = { type: 'image', attrs: { src: 'cid:x.png', alt: 'x', width: 100 } }
    e.commands.setContent({ type: 'doc', content: [{ type: 'paragraph', content: [{ type: 'text', text: prefix }, image, { type: 'hardBreak' }, { type: 'text', text: 'suite' }] }] })
    const reread = editor(e.getMarkdown())
    const images: number[] = []
    reread.state.doc.descendants((node) => {
      if (node.type.name === 'image') images.push(node.attrs.width)
    })
    expect(images).toEqual([100])
    expect(reread.state.doc.textContent).toContain('suite')
    expect(reread.state.doc.textContent).not.toContain('<img')
  })

  it('des blocs alignés imbriqués gardent chacun leur alignement, même autour d’un bloc de code', () => {
    const md = '<div align="center">\n\nA\n\n<div align="right">\n\nB\n\n</div>\n\n```\n</div>\n```\n\nC\n\n</div>'
    const e = editor(md)
    const blocks: [string, string | null][] = []
    e.state.doc.forEach(node => blocks.push([node.type.name === 'paragraph' ? node.textContent : node.type.name, node.attrs.textAlign ?? null]))
    expect(blocks).toEqual([['A', 'center'], ['B', 'right'], ['codeBlock', null], ['C', 'center']])
  })

  it('un bloc HTML (<pre>) dans un bloc aligné peut contenir ``` sans en cacher la fin', () => {
    const e = editor('<div align="center">\n\n<pre>\n```\n</pre>\n\nA\n\n</div>\n\nB')
    const blocks: [string, string | null][] = []
    e.state.doc.forEach(node => blocks.push([node.textContent, node.attrs.textAlign ?? null]))
    expect(blocks).toEqual([['<pre>\n```\n</pre>', null], ['A', 'center'], ['B', null]])
  })

  it('des blocs alignés à la suite se lisent sans que le temps n’explose', () => {
    const md = Array.from({ length: 40 }, (_, i) => `<div align="center">\n\nParagraphe ${i}\n\n</div>`).join('\n\n')
    const started = performance.now()
    const e = editor(md)
    expect(performance.now() - started).toBeLessThan(1000)
    expect(e.state.doc.childCount).toBe(40)
    expect(e.getMarkdown().trimEnd()).toBe(md)
  }, 3000)

  it('des blocs alignés imbriqués profondément se lisent aussi sans que le temps n’explose', () => {
    const depth = 30
    const md = `${'<div align="center">\n\n'.repeat(depth)}Texte${'\n\n</div>'.repeat(depth)}`
    const started = performance.now()
    const e = editor(md)
    expect(performance.now() - started).toBeLessThan(1000)
    expect(e.state.doc.child(0).attrs.textAlign).toBe('center')
  }, 3000)

  it('un bloc aligné dans une tâche d’une liste mixte est reconnu : son texte s’affiche, sans ses balises', () => {
    for (const [markdown, text] of [
      ['- [x] A\n\n  <div align="center">\n\n  B\n\n  </div>\n- C', 'ABC'],
      ['- C\n- [x] A\n\n  <div align="center">\n\n  B\n\n  </div>', 'CAB'],
      ['- [ ] A\n  - [x] B\n\n    <div align="right">\n\n    D\n\n    </div>', 'ABD'],
    ] as const) {
      const e = editor(markdown)
      const types: string[] = []
      e.state.doc.descendants(node => void types.push(node.type.name))
      expect(types, markdown).not.toContain('htmlBlock')
      expect(e.state.doc.textContent, markdown).toBe(text)
      expect(e.getMarkdown(), markdown).not.toContain('div')
    }
  })

  it('un bloc aligné dans une liste est reconnu : son texte s’affiche, sans ses balises', () => {
    const e = editor('- <div align="center">\n\n  A\n\n  </div>\n- B')
    const types: string[] = []
    e.state.doc.descendants(node => void types.push(node.type.name))
    expect(types).not.toContain('htmlBlock')
    expect(e.state.doc.textContent).toBe('AB')
  })

  it('un alignement à gauche explicite reste écrit : un texte de droite à gauche s’alignerait sinon à droite', () => {
    const md = '<div align="left">\n\nA\n\n</div>'
    const e = editor(md)
    expect(e.state.doc.child(0).attrs.textAlign).toBe('left')
    expect(e.getMarkdown().trimEnd()).toBe(md)
    const plain = editor('B')
    plain.chain().setTextSelection(1).setTextAlign('left').run()
    expect(plain.getMarkdown()).toBe('<div align="left">\n\nB\n\n</div>')
  })

  it('le même HTML tapé comme du texte reste du texte, et un autre alignement aussi', () => {
    const e = editor('')
    e.commands.insertContent({ type: 'text', text: 'voir <img src="cid:x.png" alt="" width="3"> et </div>' })
    expect(e.getMarkdown()).toBe('voir \\<img src="cid:x.png" alt="" width="3"> et \\</div>')
    const middle = editor('<div align="middle">\n\nx\n\n</div>')
    expect(middle.state.doc.child(0).type.name).toBe('htmlBlock')
  })
})

it('un lien saisi sans protocole mène au site ou à l’adresse, pas à un chemin relatif', () => {
  expect(linkTarget('exemple.fr/page')).toBe('https://exemple.fr/page')
  expect(linkTarget('julie@exemple.fr')).toBe('mailto:julie@exemple.fr')
  expect(linkTarget('http://exemple.fr')).toBe('http://exemple.fr')
  expect(linkTarget('mailto:julie@exemple.fr')).toBe('mailto:julie@exemple.fr')
  expect(linkTarget('tel:+33100000000')).toBe('tel:+33100000000')
  expect(linkTarget('#section'), 'une ancre reste une ancre').toBe('#section')
})

it.each([['<br >'], ['<br  />'], ['<BR\t/>']])('%j, que le message envoie tel quel, reste du texte dans l’éditeur', (tag) => {
  const md = `x${tag}y`
  const e = editor(md)
  expect(e.view.dom.querySelector('p br:not(.ProseMirror-trailingBreak)')).toBeNull()
  expect(e.getMarkdown()).toBe(md)
})

it('une adresse web nue reste du texte, comme dans le message envoyé ; un lien explicite reste un lien', () => {
  const md = 'voir www.exemple.fr, https://exemple.fr/a et julie@exemple.fr ou [ici](https://exemple.fr)'
  const e = editor(md)
  expect([...e.view.dom.querySelectorAll('a')].map(a => a.getAttribute('href'))).toEqual(['https://exemple.fr'])
  expect(e.getMarkdown()).toBe(md)
})

describe('listes de tâches', () => {
  it('gardent leurs cases et leur état', () => {
    const md = '- [x] terminé\n- [ ] à faire'
    const e = editor(md)
    expect(e.view.dom.querySelectorAll('input[type=checkbox]')).toHaveLength(2)
    e.chain().setTextSelection(e.state.doc.content.size - 2).insertContent({ type: 'text', text: ' vite' }).run()
    expect(e.getMarkdown().trimEnd()).toBe('- [x] terminé\n- [ ] à faire vite')
  })
})

describe('ponctuation et HTML écrit à la main', () => {
  it('un « ! » juste avant un lien reste un point d’exclamation, pas une image', () => {
    const e = editor('')
    e.commands.setContent({ type: 'doc', content: [{ type: 'paragraph', content: [{ type: 'text', text: 'Regarde !' }, { type: 'text', text: 'ici', marks: [{ type: 'link', attrs: { href: 'https://exemple.fr' } }] }, { type: 'text', text: ' Super !' }] }] })
    const md = e.getMarkdown()
    expect(md).toBe('Regarde \\![ici](https://exemple.fr) Super !')
    const reread = editor(md)
    expect(reread.view.dom.querySelector('img')).toBeNull()
    expect(reread.view.dom.querySelector('a')?.textContent).toBe('ici')
  })

  it('un bloc HTML coupé par une ligne vide : la suite redevient du texte, échappé', () => {
    const e = editor('<div>\nx\n</div>')
    e.commands.setTextSelection(e.state.doc.child(0).nodeSize - 1)
    e.commands.insertContent({ type: 'text', text: '\n\n**important**' })
    const reread = editor(e.getMarkdown())
    expect(reread.view.dom.querySelector('strong')).toBeNull()
    expect(reread.state.doc.textContent).toContain('**important**')
  })

  it('un bloc HTML qui garde ses lignes vides (<pre>) reste tel quel', () => {
    const md = '<pre>\na\n\nb\n</pre>'
    const e = editor(md)
    expect(e.state.doc.childCount).toBe(1)
    expect(e.getMarkdown().trimEnd()).toBe(md)
  })
})

describe('citations', () => {
  it('lit et écrit une citation sans interpréter son contenu', () => {
    expect(unquote('> a\n>\n> > b\n>c')).toBe('a\n\n> b\nc')
    expect(quote('a\n\n> b')).toBe('> a\n>\n> > b')
  })

  it('un message transféré reste tel quel, même après une saisie au-dessus', () => {
    const forwarded = '> De : Julie <julie@exemple.fr>\n> *pas italique* snake_case &amp; <b>\n>\n> fin'
    const e = editor(`\n\n${forwarded}`)
    expect(e.state.doc.child(e.state.doc.childCount - 1).textContent).toBe('De : Julie <julie@exemple.fr>\n*pas italique* snake_case &amp; <b>\n\nfin')
    e.chain().setTextSelection(1).insertContent('Pour info').run()
    expect(e.getMarkdown().trimEnd()).toBe(`Pour info\n\n${forwarded}`)
  })

  it('Entrée sur une ligne vide en fin de citation en sort', () => {
    const e = editor('> a')
    e.commands.setTextSelection(e.state.doc.child(0).nodeSize - 1)
    // Comme une vraie touche : `keyboardShortcut` ne rejoue pas la sélection d'une commande.
    const enter = () => e.view.someProp('handleKeyDown', f => f(e.view, new KeyboardEvent('keydown', { key: 'Enter' })))
    enter()
    enter()
    e.commands.insertContent({ type: 'text', text: 'b' })
    expect(e.getMarkdown().trimEnd()).toBe('> a\n\nb')
  })
})

describe('images collées', () => {
  it('garde la référence cid: et réserve la place d’un collage', () => {
    const md = 'Avant\n\n![capture](cid:image-1a2b.png)\n\nAprès'
    const e = editor(md)
    expect(e.getMarkdown()).toBe(md)
    expect(e.state.doc.child(1).type.name).toBe('paragraph')
    e.commands.setTextSelection(e.state.doc.content.size - 1)
    insertPlaceholders(e, ['pasting-1'], '…')
    expect(e.getMarkdown()).toContain('![…](cid:pasting-1)')
  })

  it('une image collée au milieu d’une ligne passe sur sa propre ligne', () => {
    const e = editor('Avant après')
    e.commands.setTextSelection(7)
    insertPlaceholders(e, ['pasting-1', 'pasting-2'], '…')
    expect(e.getMarkdown()).toBe('Avant   \n![…](cid:pasting-1)![…](cid:pasting-2)  \naprès')
    e.commands.insertContent({ type: 'text', text: 'la suite ' })
    expect(e.getMarkdown()).toContain('  \nla suite après')
  })

  it('collée en fin de ligne, la suite s’écrit dans un nouveau paragraphe, qui résiste à une relecture', () => {
    const e = editor('Avant')
    e.commands.focus('end')
    insertPlaceholders(e, ['pasting-1'], '…')
    e.commands.insertContent({ type: 'text', text: 'Après' })
    const md = 'Avant  \n![…](cid:pasting-1)\n\nAprès'
    expect(e.getMarkdown()).toBe(md)
    expect(editor(md).getMarkdown()).toBe(md)
  })

  it('une annulation après le collage ne ramène pas la place réservée', () => {
    const e = editor('Avant')
    e.commands.setTextSelection(6)
    insertPlaceholders(e, ['pasting-1'], '…')
    // Le collage finit plus tard : une autre étape d'annulation.
    e.view.dispatch(closeHistory(e.state.tr))
    settlePlaceholder(e, 'pasting-1', 'image-1a2b.png', 'image')
    expect(e.getMarkdown()).toBe('Avant  \n![image](cid:image-1a2b.png)\n\n')
    e.commands.undo()
    expect(e.getMarkdown()).toBe('Avant')
    e.commands.redo()
    expect(e.getMarkdown()).toBe('Avant  \n![image](cid:image-1a2b.png)\n\n')
  })

  it('un collage qui échoue retire sa place, sans qu’une annulation la ramène', () => {
    const e = editor('Avant')
    e.commands.setTextSelection(6)
    insertPlaceholders(e, ['pasting-1'], '…')
    e.view.dispatch(closeHistory(e.state.tr))
    settlePlaceholder(e, 'pasting-1', null, 'image')
    expect(e.getMarkdown()).not.toContain('pasting-1')
    e.commands.undo()
    expect(e.getMarkdown()).toBe('Avant')
    e.commands.redo()
    expect(e.getMarkdown()).not.toContain('pasting-1')
  })

  it.each([['image-1a2b.png'], [null]])('un collage annulé avant sa fin puis rétabli prend sa place définitive (%s)', (name) => {
    const e = editor('Avant')
    e.commands.setTextSelection(6)
    insertPlaceholders(e, ['pasting-1'], '…')
    e.view.dispatch(closeHistory(e.state.tr))
    e.commands.undo()
    expect(e.getMarkdown()).toBe('Avant')
    settlePlaceholder(e, 'pasting-1', name, 'image')
    e.commands.redo()
    expect(e.getMarkdown()).not.toContain('pasting-1')
    if (name) expect(e.getMarkdown()).toContain('![image](cid:image-1a2b.png)')
  })

  it.each([
    ['![a\\]b](cid:image-123.png)'],
    ['![x](<cid:image 1.png>)'],
    ['![x](<cid:a(b.png>)'],
    ['![x](cid:image-1.png "titre \\"cité\\"")'],
  ])('une image se réécrit telle quelle : %s', (md) => {
    const e = editor(md)
    expect(e.view.dom.querySelector('img.mail-image')).not.toBeNull()
    expect(e.getMarkdown()).toBe(md)
  })

  it('affiche une image collée par son aperçu', async () => {
    const preview = vi.fn(async (name: string) => (name === 'image-1a2b.png' ? 'data:image/png;base64,AA==' : null))
    const e = editor('![capture](cid:image-1a2b.png)', { preview })
    await Promise.resolve()
    const img = e.view.dom.querySelector('img.mail-image')!
    expect(preview).toHaveBeenCalledWith('image-1a2b.png')
    expect(img.getAttribute('src')).toBe('data:image/png;base64,AA==')
    expect(img.alt).toBe('capture')
  })

  it('n’affiche pas une image distante : aucune requête sans accord, comme dans le lecteur', async () => {
    const preview = vi.fn(async () => 'data:image/png;base64,AA==')
    const e = editor('![pixel](https://suivi.exemple/p.gif)', { preview })
    await Promise.resolve()
    const img = e.view.dom.querySelector('img.mail-image')!
    expect(img.hasAttribute('src')).toBe(false)
    expect(img.hasAttribute('data-remote')).toBe(true)
    expect(img.getAttribute('alt')).toBe('pixel')
    expect(preview).not.toHaveBeenCalled()
    expect(e.getMarkdown()).toBe('![pixel](https://suivi.exemple/p.gif)')
  })

  it('confie les images du presse-papiers, pas un collage qui porte du texte', () => {
    const paste = vi.fn(() => true)
    const e = editor('', { paste })
    const image = new File(['x'], 'capture.png', { type: 'image/png' })
    const event = (types: string[]) => ({ clipboardData: { files: [image], types, getData: () => '' } }) as unknown as ClipboardEvent
    const handled = (ev: ClipboardEvent) => e.view.someProp('handlePaste', f => f(e.view, ev, e.state.doc.slice(0, 0)))
    expect(handled(event(['Files']))).toBe(true)
    expect(paste).toHaveBeenCalledWith([image])
    paste.mockClear()
    expect(handled(event(['Files', 'text/plain']))).toBeFalsy()
    expect(paste).not.toHaveBeenCalled()
  })
})

describe('tableaux', () => {
  it('un tableau inséré s’écrit en Markdown', () => {
    const e = editor('')
    e.commands.insertTable({ rows: 2, cols: 2, withHeaderRow: true })
    e.commands.insertContent('Prix')
    expect(e.getMarkdown().trim()).toMatch(/^\| Prix +\| +\|\n\| -+ \| -+ \|\n\| +\| +\|$/)
  })

  it('un tableau écrit en Markdown se relit', () => {
    const e = editor('| a | b |\n| --- | --- |\n| 1 | 2 |')
    expect(e.view.dom.querySelectorAll('td')).toHaveLength(2)
  })
})

it('pas de soulignement : le message ne saurait pas le rendre', () => {
  const e = editor('bonjour')
  expect(e.schema.marks.underline).toBeUndefined()
  e.commands.selectAll()
  e.commands.keyboardShortcut('Mod-u')
  expect(e.getMarkdown()).toBe('bonjour')
})

it('⌘↩ envoie sans couper la ligne', () => {
  const submit = vi.fn()
  const e = editor('Bonjour', { submit })
  e.commands.focus('end')
  e.commands.keyboardShortcut('Mod-Enter')
  expect(submit).toHaveBeenCalledOnce()
  expect(e.getMarkdown()).toBe('Bonjour')
})

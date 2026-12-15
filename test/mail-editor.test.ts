// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from 'vitest'
import { Editor } from '@tiptap/core'
import StarterKit from '@tiptap/starter-kit'
import { Markdown } from '@tiptap/markdown'
import { closeHistory } from '@tiptap/pm/history'
import { escapeText, insertPlaceholders, mailExtensions, mailMarkdown, quote, settlePlaceholder, starterKit, unquote } from '~/utils/mailEditor'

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

describe('listes de tâches', () => {
  it('gardent leurs cases et leur état', () => {
    const md = '- [x] terminé\n- [ ] à faire'
    const e = editor(md)
    expect(e.view.dom.querySelectorAll('input[type=checkbox]')).toHaveLength(2)
    e.chain().setTextSelection(e.state.doc.content.size - 2).insertContent({ type: 'text', text: ' vite' }).run()
    expect(e.getMarkdown().trimEnd()).toBe('- [x] terminé\n- [ ] à faire vite')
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

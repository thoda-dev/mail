import { Extension, Node, ResizableNodeView, mergeAttributes, textblockTypeInputRule } from '@tiptap/core'
import type { Editor, JSONContent, MarkdownRendererHelpers, MarkdownToken, RenderContext } from '@tiptap/core'
import Heading from '@tiptap/extension-heading'
import Image from '@tiptap/extension-image'
import TextAlign from '@tiptap/extension-text-align'
import type { ImageOptions } from '@tiptap/extension-image'
import Paragraph from '@tiptap/extension-paragraph'
import { TaskItem, TaskList } from '@tiptap/extension-list'
import { TableKit } from '@tiptap/extension-table'
import { Plugin, TextSelection } from '@tiptap/pm/state'
import type { Selection, Transaction } from '@tiptap/pm/state'
import type { Node as ProseMirrorNode } from '@tiptap/pm/model'
import type { MarkdownExtensionOptions } from '@tiptap/markdown'
import { Lexer, Marked, Tokenizer } from 'marked'
import { encodeAttribute } from '~/utils/pastedImages'
import type { TokenizerObject, Tokens } from 'marked'

/** Éditeur visuel de la rédaction : il lit et écrit le même Markdown que le champ texte, tel que le message le rend. */

/** Texte d'une citation d'après sa source, sans ses `>` : comme au rendu du message, où une citation (un message transféré) reste telle qu'écrite. */
export function unquote(raw: string): string {
  return raw
    .trimEnd()
    .split('\n')
    .map((line) => {
      const rest = line.trimStart()
      const unmarked = rest.startsWith('>') ? rest.slice(1) : rest
      return unmarked.startsWith(' ') ? unmarked.slice(1) : unmarked
    })
    .join('\n')
}

/** Texte cité en Markdown, ligne à ligne. */
export function quote(text: string): string {
  return text.split('\n').map(line => (line === '' ? '>' : `> ${line}`)).join('\n')
}

/** Échappe ce que le Markdown interpréterait dans un texte saisi, sans plus : `<` ou `&` seuls, un `_` dans un mot restent lisibles dans la partie texte du message. Le HTML reste du texte, au rendu comme dans l'éditeur : seuls `<br>`, les liens entre chevrons (`<https://…>`), et `<img>` ou `<div>` que le message interprète en partie, sont protégés. */
export function escapeText(text: string): string {
  return text
    .replace(/[\\`*[\]~]/g, '\\$&')
    .replace(/(?<![\p{L}\p{N}])_|_(?![\p{L}\p{N}])/gu, '\\_')
    .replace(/<(?=br\s*\/?>|(?:img|\/?div)\b|[a-z][a-z0-9+.-]{1,31}:[^\s<>]*>|[^\s<>@]+@[^\s<>]+>)/gi, '\\<')
    .replace(/&(?=#?\w+;)/g, '\\&')
}

/** Échappe les débuts de ligne qui ouvriraient un bloc (titre, citation, liste, bloc HTML, bloc de code indenté, soulignement de titre, ligne de tableau) dans le Markdown d'un paragraphe. */
export function escapeLineStarts(markdown: string): string {
  return markdown
    .split('\n')
    // Un retrait de quatre colonnes en tête de paragraphe ouvrirait un bloc de code : il passe en espaces insécables, qui le gardent à l'écran comme dans le message.
    .map((line, i) => (i === 0 ? line.replace(/^[ \t]+/, indent => (/\t| {4}/.test(indent) ? indent.replace(/\t/g, '    ').replace(/ /g, '\u00a0') : indent)) : line))
    .map(line => line
      .replace(/^( {0,3})(#{1,6}(?=[ \t]|$)|>|<(?=[a-z/!?])(?!img src="cid:)|[-+](?=[ \t]|$)|[-=](?=[-= \t]*$))/i, '$1\\$2')
      .replace(/^( {0,3}\d{1,9})([.)])(?=[ \t]|$)/, '$1\\$2')
      .replace(/^[ \t]*\|?[ \t]*:?-+:?[ \t]*(?:\|[ \t]*:?-+:?[ \t]*)*\|?[ \t]*$/, row => row.replace(/\|/g, '\\|')))
    .join('\n')
}

const textOf = (node: JSONContent) => (node.content ?? []).map(child => child.text ?? '').join('')

/** `<br>`, `<br/>`, `<br />`, et seulement eux : un retour à la ligne, comme au rendu du message (`line_break` côté Rust). */
const lineBreak = (html: string) => /^<br(?:\/| \/)?>$/i.test(html.trim())

/** Image collée redimensionnée, seule forme de `<img>` que le message rend (comme `sized_image` côté Rust). */
const SIZED_IMAGE = /^<img src="cid:([^"\s<>]+)" alt="([^"<>]*)" width="([1-9][0-9]{0,3})"\s*\/?>$/i

const decodeAttribute = (value: string) => value.replace(/&quot;/g, '"').replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&amp;/g, '&')

/** Jeton d'image d'une image collée redimensionnée. */
function sizedImage(html: string) {
  const match = SIZED_IMAGE.exec(html.trim())
  return match && { type: 'image', raw: html, href: `cid:${match[1]}`, text: decodeAttribute(match[2]!), title: null, width: Number(match[3]), tokens: [] }
}

/** Balise écrite à la main dans une ligne : affichée en texte, réécrite à l'identique. */
export const LiteralHtmlInline = Node.create({
  name: 'htmlInline',
  group: 'inline',
  inline: true,
  atom: true,
  addAttributes: () => ({ raw: { default: '' } }),
  parseHTML: () => [{ tag: 'span[data-html-inline]', getAttrs: element => ({ raw: element.textContent ?? '' }) }],
  renderHTML: ({ node }) => ['span', { 'data-html-inline': '' }, node.attrs.raw],
  renderText: ({ node }) => node.attrs.raw,
  markdownTokenName: 'htmlInline',
  parseMarkdown: (token, helpers) => helpers.createNode('htmlInline', { raw: token.raw ?? '' }),
  renderMarkdown: node => node.attrs?.raw ?? '',
})

/** Texte saisi sur plusieurs paragraphes, échappé paragraphe par paragraphe. */
const paragraphs = (text: string) => text.split(/\n[ \t]*\n/).map(part => escapeLineStarts(escapeText(part))).join('\n\n')

/** `html` est un seul bloc HTML pour le Markdown : une ligne vide ne l'a pas terminé (`<pre>`, commentaire…). */
const oneHtmlBlock = (html: string) => {
  const tokens = new Lexer({ gfm: true }).blockTokens(html, []).filter(token => token.type !== 'space')
  return tokens.length === 1 && tokens[0]!.type === 'html'
}

/** Bloc HTML écrit à la main : du texte, comme au rendu du message. */
export const LiteralHtml = Node.create({
  name: 'htmlBlock',
  group: 'block',
  content: 'text*',
  marks: '',
  code: true,
  parseHTML: () => [{ tag: 'div[data-html-block]', preserveWhitespace: 'full' }],
  renderHTML: ({ HTMLAttributes }) => ['div', mergeAttributes(HTMLAttributes, { 'data-html-block': '' }), 0],
  markdownTokenName: 'htmlBlock',
  parseMarkdown: (token, helpers) => helpers.createNode('htmlBlock', undefined, token.text ? [helpers.createTextNode(token.text)] : []),
  // Modifié au point de ne plus commencer par une balise, il redevient un paragraphe de texte ; coupé par une ligne vide qui le terminerait, la suite aussi.
  renderMarkdown: (node) => {
    const text = textOf(node)
    if (!/^ {0,3}</.test(text)) return paragraphs(text)
    const [first, ...rest] = text.split(/(\n[ \t]*\n)/)
    let raw = first!
    while (rest.length && oneHtmlBlock(raw + rest[0]! + rest[1]!)) raw += rest.splice(0, 2).join('')
    const after = rest.filter((_, i) => i % 2 === 1).join('\n\n')
    return after.trim() ? `${raw}\n\n${paragraphs(after)}` : raw
  },
})

/** Citation : du texte brut sur plusieurs lignes, sans mise en forme, puisque le message l'envoie telle qu'écrite. */
export const LiteralQuote = Node.create({
  name: 'blockquote',
  group: 'block',
  content: 'text*',
  marks: '',
  code: true,
  defining: true,
  parseHTML: () => [{ tag: 'blockquote', preserveWhitespace: 'full' }],
  renderHTML: ({ HTMLAttributes }) => ['blockquote', mergeAttributes(HTMLAttributes), 0],
  markdownTokenName: 'blockquote',
  parseMarkdown: (token, helpers) => {
    const text = unquote(token.raw ?? '')
    return helpers.createNode('blockquote', undefined, text ? [helpers.createTextNode(text)] : [])
  },
  renderMarkdown: node => (textOf(node) ? quote(textOf(node)) : ''),
  addInputRules() {
    return [textblockTypeInputRule({ find: /^\s*>\s$/, type: this.type })]
  },
  addKeyboardShortcuts() {
    return {
      // Entrée sur une ligne vide à la fin de la citation : on en sort, sans cette ligne.
      Enter: ({ editor }) => {
        const { $from, empty } = editor.state.selection
        if (!empty || $from.parent.type !== this.type) return false
        if ($from.parentOffset !== $from.parent.content.size || !$from.parent.textContent.endsWith('\n')) return false
        return editor.commands.command(({ tr, state }) => {
          const after = $from.after() - 1
          tr.delete($from.pos - 1, $from.pos).insert(after, state.schema.nodes.paragraph!.create())
          tr.setSelection(TextSelection.create(tr.doc, after + 1))
          return true
        })
      },
    }
  },
})

/** Lecture du Markdown : le HTML écrit à la main reste du texte, comme au rendu du message, sauf un retour à la ligne et une image collée redimensionnée. */
const literalHtml: TokenizerObject = {
  tag(src) {
    const token = Tokenizer.prototype.tag.call(this, src)
    if (!token) return token
    const literal = lineBreak(token.raw) ? { type: 'br', raw: token.raw } : sizedImage(token.raw) ?? { type: 'htmlInline', raw: token.raw }
    return literal as unknown as Tokens.Tag
  },
  // Une adresse nue (`www.exemple.fr`, `https://…`) reste du texte : le message ne la lie pas. `undefined`, et non `false` qui rendrait la main à marked.
  url: () => undefined,
  html(src) {
    const token = Tokenizer.prototype.html.call(this, src)
    if (!token) return token
    const image = sizedImage(token.raw)
    const block = image ? { type: 'paragraph', raw: token.raw, text: token.raw.trim(), tokens: [image] } : { type: 'htmlBlock', raw: token.raw, text: token.raw.trimEnd() }
    return block as unknown as Tokens.HTML
  },
}

/** Lecteur du message : ses blocs alignés regroupés (`groupAligned`). */
class MailLexer extends Lexer {
  override lex(src: string) {
    return groupAligned(super.lex(src) as unknown as MarkdownToken[]) as unknown as ReturnType<Lexer['lex']>
  }
}

/** Options de l'extension Markdown : son propre lecteur, pour chaque éditeur. */
export function mailMarkdown(): Partial<MarkdownExtensionOptions> {
  const marked = new Marked({ gfm: true, tokenizer: literalHtml })
  marked.Lexer = MailLexer as unknown as typeof Lexer
  // Les tâches d'une liste mixte sont relues par `lexer()`, qui ne passe pas par `marked.Lexer`.
  const lexer = marked.lexer.bind(marked)
  marked.lexer = (src, options) => groupAligned(lexer(src, options) as unknown as MarkdownToken[]) as unknown as ReturnType<typeof lexer>
  return { marked: marked as unknown as MarkdownExtensionOptions['marked'] }
}

type TextEncoding = { encodeTextForMarkdown: (text: string, node: JSONContent, parent?: JSONContent) => string }

/** Texte saisi : échappé au plus juste (voir `escapeText`). */
export const MailText = Extension.create({
  name: 'mailText',
  // Après l'extension Markdown, qui crée `editor.markdown`.
  priority: 50,
  onBeforeCreate() {
    // Méthode interne de @tiptap/markdown : les tests vérifient qu'elle sert toujours.
    const manager = this.editor.markdown as unknown as TextEncoding | undefined
    if (!manager) return
    const encode = manager.encodeTextForMarkdown.bind(manager)
    // Le texte d'un code reste tel quel : seul un texte que l'encodage d'origine modifie est échappé.
    manager.encodeTextForMarkdown = (text, node, parent) => (encode(text, node, parent) === text ? text : escapeText(text))
  },
})

/** Image en Markdown, ses attributs échappés : texte, destination (entre chevrons si elle a des espaces ou des parenthèses), titre. */
export function imageMarkdown(src: string, alt: string, title?: string | null): string {
  const text = alt.replace(/[\\[\]]/g, '\\$&')
  const destination = src !== '' && !/[\s()<>\\]/.test(src) ? src : `<${src.replace(/[\\<>]/g, '\\$&')}>`
  const titled = title ? ` "${title.replace(/["\\]/g, '\\$&')}"` : ''
  return `![${text}](${destination}${titled})`
}

type Settled = Map<string, { name: string | null, alt: string }>
/** Collages terminés, par place réservée : une place qui revient (rétablissement après annulation) prend aussitôt sa valeur définitive. */
const settledPastes = new WeakMap<Editor, Settled>()

/** Applique les collages terminés aux places réservées du document. */
function applySettled(doc: ProseMirrorNode, tr: Transaction, settled: Settled) {
  doc.descendants((node, pos) => {
    if (node.type.name !== 'image' || !String(node.attrs.src).startsWith('cid:')) return
    const done = settled.get(String(node.attrs.src).slice(4))
    if (!done) return
    const at = tr.mapping.map(pos)
    if (done.name) tr.setNodeMarkup(at, undefined, { ...node.attrs, src: `cid:${done.name}`, alt: done.alt })
    else tr.delete(at, at + node.nodeSize)
  })
  return tr.setMeta('addToHistory', false)
}

export interface MailImageOptions extends ImageOptions {
  /** Adresse affichable d'une image collée (`cid:nom`), `null` tant qu'elle n'en a pas. */
  preview: (name: string) => Promise<string | null>
}

/** Image en Markdown, ou en `<img width>` si c'est une image collée redimensionnée. */
function writeImage(attrs: Record<string, unknown>) {
  const src = String(attrs.src ?? '')
  const alt = String(attrs.alt ?? '')
  const name = /^cid:([^"\s<>]+)$/.exec(src)?.[1]
  const width = Number(attrs.width)
  if (!name || !(width > 0)) return imageMarkdown(src, alt, attrs.title as string | null)
  return `<img src="cid:${name}" alt="${encodeAttribute(alt)}" width="${Math.min(9999, Math.max(1, Math.round(width)))}">`
}

/** Image collée : `cid:nom` dans le texte, son fichier à l'écran, redimensionnable. Une image distante reste inerte. */
export const MailImage = Image.extend<MailImageOptions>({
  addOptions() {
    return { ...this.parent!(), preview: async () => null }
  },
  parseMarkdown: (token, helpers) => helpers.createNode('image', { src: token.href, alt: token.text, title: token.title, width: token.width ?? null }),
  renderMarkdown: node => writeImage(node.attrs ?? {}),
  addProseMirrorPlugins() {
    const editor = this.editor
    return [...(this.parent?.() ?? []), new Plugin({
      appendTransaction: (transactions, _old, state) => {
        const settled = settledPastes.get(editor)
        if (!settled?.size || !transactions.some(t => t.docChanged)) return null
        const tr = applySettled(state.doc, state.tr, settled)
        return tr.docChanged ? tr : null
      },
    })]
  },
  addNodeView() {
    return ({ node, getPos, editor }) => {
      const img = document.createElement('img')
      img.className = 'mail-image'
      let shown = ''
      const show = (src: string, alt: string) => {
        img.alt = alt
        if (src === shown) return
        shown = src
        const name = src.startsWith('cid:') ? src.slice(4) : null
        img.removeAttribute('src')
        delete img.dataset.remote
        // Une image distante n'est pas chargée (pixel de suivi, adresse IP) : son texte tient sa place.
        if (name === null) {
          delete img.dataset.pending
          img.dataset.remote = ''
          return
        }
        img.dataset.pending = ''
        void this.options.preview(name).then((url) => {
          if (shown !== src) return
          if (url) img.src = url
          // Sans aperçu, son texte remplace l'image.
          if (url || !name.startsWith('pasting-')) delete img.dataset.pending
        })
      }
      show(node.attrs.src ?? '', node.attrs.alt ?? '')
      // Seule une image collée a une largeur : le message ne redimensionne pas une image distante.
      const pasted = (attrs: Record<string, unknown>) => String(attrs.src ?? '').startsWith('cid:')
      if (!pasted(node.attrs)) {
        return {
          dom: img,
          update: (updated) => {
            if (updated.type !== node.type || pasted(updated.attrs)) return false
            show(updated.attrs.src ?? '', updated.attrs.alt ?? '')
            return true
          },
        }
      }
      // Seule la largeur compte, comme dans le message : la hauteur fixée pendant un glissement est retirée, l'image garde ses proportions.
      const size = (width: unknown) => {
        img.style.width = width ? `${width}px` : ''
        img.style.height = ''
      }
      return new ResizableNodeView({
        element: img,
        editor,
        node,
        getPos,
        onResize: (width) => {
          img.style.width = `${width}px`
        },
        onCommit: (width) => {
          const pos = getPos()
          size(Math.round(width))
          if (pos === undefined) return
          editor.chain().setNodeSelection(pos).updateAttributes(this.name, { width: Math.round(width), height: null }).run()
        },
        onUpdate: (updated) => {
          if (!pasted(updated.attrs)) return false
          show(updated.attrs.src ?? '', updated.attrs.alt ?? '')
          size(updated.attrs.width)
          return true
        },
        options: { preserveAspectRatio: true, min: { width: 16, height: 16 } },
      })
    }
  },
})

type Alignment = 'left' | 'center' | 'right'
const ALIGNMENTS = ['left', 'center', 'right']
/** Blocs que le message sait aligner : un paragraphe ou un titre hors liste, tableau ou citation. */
const ALIGNABLE = ['paragraph', 'heading']

/** Contenu d'un bloc aligné, sans ses lignes vides du bord, que l'éditeur lirait comme des paragraphes vides. */
function content(tokens: MarkdownToken[]): MarkdownToken[] {
  const from = tokens.findIndex(t => t.type !== 'space')
  if (from < 0) return []
  const blocks = tokens.slice(from)
  while (blocks.at(-1)!.type === 'space') blocks.pop()
  const last = blocks.at(-1)!
  return [...blocks.slice(0, -1), { ...last, raw: (last.raw ?? '').replace(/\n+$/, '') }]
}

/** Lignes d'un bloc aligné : `<div align>` et `</div>`, chacune un bloc HTML à elle seule, donc suivie d'une ligne vide (comme côté Rust). */
const OPEN_LINE = /^ {0,3}<div align="(left|center|right)">[ \t]*$/i
const CLOSE_LINE = /^ {0,3}<\/div>[ \t]*$/i

type AlignedToken = { type: 'alignedBlock', raw: string, align: string, tokens: MarkdownToken[] }

/** Regroupe en blocs alignés les blocs du message compris entre un `<div align>` et son `</div>`, imbriqués compris, en un seul passage. Un `</div>` dans un bloc de code ou un bloc HTML en fait partie : il ne ferme rien. Pas refermé, un bloc va jusqu'à la fin, comme au rendu. */
function groupAligned(tokens: MarkdownToken[]): MarkdownToken[] {
  const root: MarkdownToken[] = []
  const open: AlignedToken[] = []
  const close = () => {
    const block = open.pop()!
    block.tokens = content(block.tokens)
  }
  for (const token of tokens) {
    const html = token.type === 'htmlBlock' ? String(token.text ?? '').trimEnd() : null
    const align = html === null ? null : OPEN_LINE.exec(html)?.[1]
    const into = open.at(-1)?.tokens ?? root
    if (align) {
      const block: AlignedToken = { type: 'alignedBlock', raw: html!, align: align.toLowerCase(), tokens: [] }
      into.push(block as MarkdownToken)
      open.push(block)
    }
    else if (html !== null && open.length && CLOSE_LINE.test(html)) {
      close()
    }
    else {
      // Dans une liste aussi : l'enveloppe reconnue, son alignement est ensuite neutralisé (voir `MailAlign`).
      if (token.type === 'list') {
        for (const item of (token.items ?? []) as MarkdownToken[]) item.tokens = groupAligned(item.tokens ?? [])
      }
      // Liste de tâches (`TaskList`) : le contenu de chaque tâche est à part.
      if (token.type === 'taskList') {
        for (const item of (token.items ?? []) as MarkdownToken[]) item.nestedTokens = groupAligned((item.nestedTokens ?? []) as MarkdownToken[])
      }
      into.push(token)
    }
  }
  while (open.length) close()
  return root
}

/** Le Markdown d'un bloc, dans son `<div align>` s'il est aligné, à gauche compris : le message a `dir="auto"`, un texte de droite à gauche s'alignerait sinon à droite. */
function aligned(markdown: string, node: JSONContent, context: RenderContext) {
  const align = node.attrs?.textAlign as string | null | undefined
  if (context.parentType !== 'doc' || !align || !ALIGNMENTS.includes(align) || !markdown) return markdown
  return `<div align="${align}">\n\n${markdown}\n\n</div>`
}

/** Alignement à gauche, au centre ou à droite des paragraphes et des titres, écrit dans un `<div align>`. */
export const MailAlign = Extension.create({
  name: 'mailAlign',
  markdownTokenName: 'alignedBlock',
  // Un bloc aligné à l'intérieur garde le sien.
  parseMarkdown: (token, helpers) => helpers.parseBlockChildren!(token.tokens ?? []).map(node => (ALIGNABLE.includes(node.type ?? '') && !node.attrs?.textAlign ? { ...node, attrs: { ...node.attrs, textAlign: token.align } } : node)),
  addProseMirrorPlugins() {
    // Dans une liste, un tableau ou une citation, un alignement ne s'écrirait pas : il ne s'affiche pas non plus.
    return [new Plugin({
      appendTransaction: (transactions, _old, state) => {
        if (!transactions.some(t => t.docChanged)) return null
        const tr = state.tr
        state.doc.descendants((node, pos, parent) => {
          if (parent !== state.doc && ALIGNABLE.includes(node.type.name) && node.attrs.textAlign) tr.setNodeAttribute(pos, 'textAlign', null)
          return node.isBlock
        })
        // Dans l'historique, avec la transformation qui l'a causée : l'annuler rend aussi l'alignement.
        return tr.docChanged ? tr : null
      },
    })]
  },
})

/** Alignement du bloc de la sélection (`left` par défaut), `null` s'il ne s'aligne pas (liste, tableau, citation). */
export function alignmentAt(selection: Selection): Alignment | null {
  const { $from } = selection
  const block = $from.depth > 0 ? $from.node(1) : $from.nodeAfter
  if (!block || !ALIGNABLE.includes(block.type.name)) return null
  return block.attrs.textAlign ?? 'left'
}

/** Titre, aligné s'il le faut. */
export const MailHeading = Heading.extend({
  renderMarkdown(node, helpers: MarkdownRendererHelpers, context: RenderContext) {
    return aligned(this.parent!(node, helpers, context), node, context)
  },
})

/** Paragraphe : une image seule y reste, au lieu d'en sortir comme une image en bloc ; un début de ligne qui ouvrirait un bloc est échappé. */
export const MailParagraph = Paragraph.extend({
  renderMarkdown(node, helpers, context) {
    // Une image redimensionnée seule sur la première ligne non vide, même après des espaces, ouvrirait un bloc HTML : son retour à la ligne, simple ou forcé (le message rend les deux de la même façon), passe en `\`.
    const markdown = escapeLineStarts(this.parent!(node, helpers, context)).replace(/^((?:[ \t]*\n)*[ \t]*)(<img [^\n]*>)[ \t]*\n/, (line, before: string, image: string) => (SIZED_IMAGE.test(image) ? `${before}${image}\\\n` : line))
    return aligned(markdown, node, context)
  },
  parseMarkdown(token, helpers) {
    const tokens = token.tokens ?? []
    return tokens.length === 1 && tokens[0]!.type === 'image'
      ? helpers.createNode('paragraph', undefined, helpers.parseInline(tokens))
      : this.parent!(token, helpers)
  },
})

/** Destination d'un lien saisi : une adresse e-mail en `mailto:`, un site sans protocole en `https://`, sans quoi le lien serait relatif à la messagerie du destinataire. Une ancre (`#section`) reste telle quelle. */
export function linkTarget(input: string): string {
  const href = input.trim()
  // Un protocole, ou une ancre dans le message (`#section`), reste tel quel.
  if (/^[a-z][a-z0-9+.-]*:/i.test(href) || href.startsWith('#')) return href
  if (/^[^\s@/:]+@[^\s@/:]+\.[^\s@/:]+$/.test(href)) return `mailto:${href}`
  return `https://${href.replace(/^\/+/, '')}`
}

/** ⌘↩ envoie, au lieu d'un retour à la ligne. */
export const SubmitShortcut = Extension.create<{ submit: () => void }>({
  name: 'submitShortcut',
  priority: 1000,
  addOptions: () => ({ submit: () => {} }),
  addKeyboardShortcuts() {
    return { 'Mod-Enter': () => (this.options.submit(), true) }
  },
})

/** Images du presse-papiers : `paste` les prend en charge s'il renvoie `true`. */
export const ImagePaste = Extension.create<{ paste: (images: File[]) => boolean }>({
  name: 'imagePaste',
  addOptions: () => ({ paste: () => false }),
  addProseMirrorPlugins() {
    return [new Plugin({
      props: {
        handlePaste: (_view, event) => {
          const data = event.clipboardData
          const images = [...(data?.files ?? [])].filter(f => f.type.startsWith('image/'))
          // Un collage qui porte aussi du texte (tableur, traitement de texte) colle son texte.
          if (!images.length || data?.types.includes('text/plain')) return false
          return this.options.paste(images)
        },
      },
    })]
  },
})

/** Options de StarterKit : la citation, le titre et le paragraphe sont les nôtres ; pas de soulignement, que le message ne rend pas. */
export const starterKit = { blockquote: false, heading: false, paragraph: false, underline: false } as const

/** Extensions ajoutées à celles de l'éditeur (StarterKit, Markdown). */
export function mailExtensions(options: { preview: MailImageOptions['preview'], submit: () => void, paste: (images: File[]) => boolean, taskLabel?: (text: string) => string }) {
  return [
    MailParagraph,
    MailHeading,
    MailAlign,
    TextAlign.configure({ types: ALIGNABLE, alignments: ALIGNMENTS }),
    LiteralQuote,
    LiteralHtml,
    LiteralHtmlInline,
    TaskList,
    TaskItem.configure({ nested: true, a11y: { checkboxLabel: node => options.taskLabel?.(node.textContent) ?? node.textContent } }),
    MailText,
    // Dans la ligne, comme une image collée dans un mail : le curseur reste juste après elle.
    MailImage.configure({ preview: options.preview, inline: true }),
    TableKit.configure({ table: { resizable: false } }),
    SubmitShortcut.configure({ submit: options.submit }),
    ImagePaste.configure({ paste: options.paste }),
  ]
}

/** Fin d'un collage : l'image prend sa place réservée (`cid:name`), ou la quitte si le collage a échoué (`null`). Hors de l'historique : une annulation retire le collage entier, sans jamais ramener la place réservée ; un rétablissement la remet à sa valeur définitive. */
export function settlePlaceholder(editor: Editor, place: string, name: string | null, alt: string) {
  const settled = settledPastes.get(editor) ?? new Map()
  settledPastes.set(editor, settled.set(place, { name, alt }))
  const tr = applySettled(editor.state.doc, editor.state.tr, settled)
  if (tr.docChanged) editor.view.dispatch(tr)
}

/** Réserve la place des images en cours de collage (`cid:place`) à la sélection, seules sur leur ligne : la suite s'écrit en dessous. En fin de paragraphe, un nouveau paragraphe plutôt qu'un retour à la ligne final, que le Markdown ne garderait pas. */
export function insertPlaceholders(editor: Editor, places: string[], alt: string) {
  const { $from, $to } = editor.state.selection
  const images = places.map(place => ({ type: 'image', attrs: { src: `cid:${place}`, alt } }))
  const lineBreak = { type: 'hardBreak' }
  const before = $from.parentOffset > 0 && $from.nodeBefore?.type.name !== 'hardBreak' ? [lineBreak] : []
  const atEnd = $to.parentOffset === $to.parent.content.size
  const after = atEnd || $to.nodeAfter?.type.name === 'hardBreak' ? [] : [lineBreak]
  const chain = editor.chain().focus().insertContent([...before, ...images, ...after])
  if (atEnd) chain.splitBlock()
  chain.run()
}

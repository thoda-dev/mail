<script setup lang="ts">
import type { EditorToolbarItem } from '@nuxt/ui'
import type { Editor } from '@tiptap/core'
import { useI18n } from 'vue-i18n'
import { alignmentAt, insertPlaceholders, mailExtensions, mailMarkdown, settlePlaceholder, starterKit } from '~/utils/mailEditor'

/** Éditeur visuel de la rédaction. Il lit et écrit le Markdown du brouillon : passer au champ Markdown ne change rien au message. */
const props = defineProps<{
  readonly?: boolean
  /** Réponse sous le fil : une zone plus basse. */
  compact?: boolean
  /** Adresse affichable d'une image collée (`cid:nom`). */
  preview: (name: string) => Promise<string | null>
  /** Images collées : `reserve` réserve leurs places au curseur. `false` si le collage n'est pas pris en charge. */
  pasteImages: (images: File[], reserve: (places: string[]) => void) => boolean
}>()
const body = defineModel<string>({ required: true })
const emit = defineEmits<{ focus: [], submit: [] }>()

const { t } = useI18n()
const root = ref<{ editor?: Editor }>()

const extensions = mailExtensions({
  preview: name => props.preview(name),
  submit: () => emit('submit'),
  taskLabel: text => t('composer.editor.taskLabel', { text }),
  paste: images => props.pasteImages(images, (places) => {
    const editor = root.value?.editor
    if (editor) insertPlaceholders(editor, places, '…')
  }),
})

function toolbar(editor: Editor): EditorToolbarItem[][] {
  const run = (command: (chain: ReturnType<Editor['chain']>) => ReturnType<Editor['chain']>) => () => command(editor.chain().focus()).run()
  const inTable = editor.isActive('table')
  // Le bloc du curseur, même quand une image y est sélectionnée : l'aligner aligne l'image.
  const alignment = alignmentAt(editor.state.selection)
  const align = (value: 'left' | 'center' | 'right', icon: string, label: string): EditorToolbarItem => ({
    icon,
    tooltip: { text: t(label) },
    active: alignment === value,
    disabled: alignment === null,
    onClick: run(c => (value === 'left' ? c.unsetTextAlign() : c.setTextAlign(value))),
  })
  return [
    [{
      icon: 'i-lucide-heading',
      tooltip: { text: t('composer.editor.heading') },
      content: { align: 'start' },
      items: [
        { kind: 'paragraph', label: t('composer.editor.paragraph'), icon: 'i-lucide-type' },
        { kind: 'heading', level: 1, label: t('composer.editor.heading1'), icon: 'i-lucide-heading-1' },
        { kind: 'heading', level: 2, label: t('composer.editor.heading2'), icon: 'i-lucide-heading-2' },
        { kind: 'heading', level: 3, label: t('composer.editor.heading3'), icon: 'i-lucide-heading-3' },
      ],
    }],
    [
      { kind: 'mark', mark: 'bold', icon: 'i-lucide-bold', tooltip: { text: t('composer.editor.bold') } },
      { kind: 'mark', mark: 'italic', icon: 'i-lucide-italic', tooltip: { text: t('composer.editor.italic') } },
      { kind: 'mark', mark: 'strike', icon: 'i-lucide-strikethrough', tooltip: { text: t('composer.editor.strike') } },
      { kind: 'mark', mark: 'code', icon: 'i-lucide-code', tooltip: { text: t('composer.editor.code') } },
    ],
    [
      { kind: 'bulletList', icon: 'i-lucide-list', tooltip: { text: t('composer.editor.bulletList') } },
      { kind: 'orderedList', icon: 'i-lucide-list-ordered', tooltip: { text: t('composer.editor.orderedList') } },
      { kind: 'taskList', icon: 'i-lucide-list-checks', tooltip: { text: t('composer.editor.taskList') } },
    ],
    [
      align('left', 'i-lucide-align-left', 'composer.editor.alignLeft'),
      align('center', 'i-lucide-align-center', 'composer.editor.alignCenter'),
      align('right', 'i-lucide-align-right', 'composer.editor.alignRight'),
    ],
    [
      { slot: 'link' as const },
      {
        icon: 'i-lucide-table',
        tooltip: { text: t('composer.editor.table') },
        active: inTable,
        content: { align: 'start' },
        items: [
          [{ label: t('composer.editor.insertTable'), icon: 'i-lucide-table', disabled: inTable, onSelect: run(c => c.insertTable({ rows: 3, cols: 3, withHeaderRow: true })) }],
          [
            { label: t('composer.editor.addRow'), icon: 'i-lucide-between-horizontal-start', disabled: !inTable, onSelect: run(c => c.addRowAfter()) },
            { label: t('composer.editor.addColumn'), icon: 'i-lucide-between-vertical-start', disabled: !inTable, onSelect: run(c => c.addColumnAfter()) },
            { label: t('composer.editor.deleteRow'), icon: 'i-lucide-rows-2', disabled: !inTable, onSelect: run(c => c.deleteRow()) },
            { label: t('composer.editor.deleteColumn'), icon: 'i-lucide-columns-2', disabled: !inTable, onSelect: run(c => c.deleteColumn()) },
          ],
          [{ label: t('composer.editor.deleteTable'), icon: 'i-lucide-trash-2', color: 'error', disabled: !inTable, onSelect: run(c => c.deleteTable()) }],
        ],
      },
    ],
  ]
}

watch(() => props.readonly, (readonly) => {
  root.value?.editor?.setEditable(!readonly)
})

function focus() {
  root.value?.editor?.commands.focus('end')
}

/** Fin d'un collage : voir `settlePlaceholder`. */
function settle(place: string, name: string | null, alt: string) {
  const editor = root.value?.editor
  if (editor) settlePlaceholder(editor, place, name, alt)
}

defineExpose({ focus, focused: () => root.value?.editor?.isFocused ?? false, settle })
</script>

<template>
  <UEditor
    ref="root"
    v-slot="{ editor }"
    v-model="body"
    content-type="markdown"
    :markdown="mailMarkdown()"
    :starter-kit="starterKit"
    :image="false"
    :mention="false"
    :extensions="extensions"
    :editable="!readonly"
    :placeholder="{ placeholder: t('composer.editor.placeholder'), mode: 'firstLine' }"
    :aria-label="t('composer.bodyLabel')"
    class="w-full rounded-md bg-default ring ring-inset ring-accented focus-within:ring-2 focus-within:ring-primary"
    :ui="{
      content: ['overflow-y-auto', compact ? 'min-h-24 max-h-80' : 'min-h-64 max-h-[60vh]'],
      base: [
        'px-3 py-2 sm:px-3 *:my-2 text-sm [&_p]:leading-6',
        '[&_h1]:text-xl [&_h2]:text-lg [&_h3]:text-base',
        '[&_blockquote]:not-italic [&_blockquote]:text-muted [&_blockquote]:border-s-2 [&_blockquote]:ps-3 [&_blockquote]:whitespace-pre-wrap',
        '[&_table]:border-collapse [&_table]:my-3 [&_:is(td,th)]:border [&_:is(td,th)]:border-default [&_:is(td,th)]:px-2 [&_:is(td,th)]:py-1 [&_:is(td,th)]:align-top [&_:is(td,th)]:min-w-16 [&_:is(td,th)>p]:my-0',
        '[&_th]:bg-elevated [&_th]:font-semibold [&_th]:text-start [&_.selectedCell]:bg-primary/10',
        '[&_ul[data-type=taskList]]:list-none [&_ul[data-type=taskList]]:ps-1 [&_ul[data-type=taskList]>li]:flex [&_ul[data-type=taskList]>li]:items-start [&_ul[data-type=taskList]>li]:gap-2 [&_ul[data-type=taskList]>li>label]:mt-1 [&_ul[data-type=taskList]>li>div]:flex-1',
        '[&_[data-html-block]]:whitespace-pre-wrap',
        '[&_[data-resize-handle]]:size-2.5 [&_[data-resize-handle]]:-m-1 [&_[data-resize-handle]]:rounded-full [&_[data-resize-handle]]:bg-primary [&_[data-resize-handle]]:ring-2 [&_[data-resize-handle]]:ring-(--ui-bg) [&_[data-resize-handle]]:opacity-0 [&_[data-resize-handle]]:transition-opacity',
        '[&_[data-resize-handle=bottom-left]]:cursor-nesw-resize [&_[data-resize-handle=top-right]]:cursor-nesw-resize [&_[data-resize-handle=top-left]]:cursor-nwse-resize [&_[data-resize-handle=bottom-right]]:cursor-nwse-resize',
        '[&_[data-resize-container]:hover_[data-resize-handle]]:opacity-100 [&_.ProseMirror-selectednode_[data-resize-handle]]:opacity-100 [&_[data-resize-state=true]_[data-resize-handle]]:opacity-100 [&_.ProseMirror-selectednode_img]:outline-2 [&_.ProseMirror-selectednode_img]:outline-primary',
        '[&_img[data-remote]]:rounded-sm [&_img[data-remote]]:border [&_img[data-remote]]:border-dashed [&_img[data-remote]]:border-accented [&_img[data-remote]]:px-1 [&_img[data-remote]]:text-muted [&_img]:inline-block [&_img]:max-w-full [&_img:not([style*=width])]:max-h-96 [&_img[data-pending]]:h-16 [&_img[data-pending]]:w-24 [&_img[data-pending]]:bg-elevated [&_img[data-pending]]:animate-pulse',
      ],
    }"
    @focus="emit('focus')"
  >
    <UEditorToolbar
      :editor="editor"
      :items="toolbar(editor)"
      class="border-b border-default px-1 py-1"
    >
      <template #link>
        <ComposerLinkPopover :editor="editor" />
      </template>
    </UEditorToolbar>
  </UEditor>
</template>

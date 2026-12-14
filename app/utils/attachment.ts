import { intlLocale, t } from '~/i18n'

/** Taille lisible : « 850 o », « 12 Ko », « 1,4 Mo » (« 850 B », « 12 KB » en anglais). */
export function formatSize(bytes: number): string {
  if (bytes < 1024) return t('reader.attachment.bytes', { n: bytes })
  const units = ['kb', 'mb', 'gb'] as const
  let value = bytes / 1024
  let unit = 0
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024
    unit++
  }
  const rounded = value < 10 ? Math.round(value * 10) / 10 : Math.round(value)
  return t(`reader.attachment.${units[unit]}`, { n: rounded.toLocaleString(intlLocale()) })
}

/** Icône d'une pièce jointe selon son type. */
export function attachmentIcon(mime: string, filename: string): string {
  const ext = filename.split('.').pop()?.toLowerCase() ?? ''
  if (mime.startsWith('image/')) return 'i-lucide-file-image'
  if (mime.startsWith('video/')) return 'i-lucide-file-video'
  if (mime.startsWith('audio/')) return 'i-lucide-file-audio'
  if (mime === 'application/pdf' || ext === 'pdf') return 'i-lucide-file-text'
  if (['zip', 'rar', '7z', 'gz', 'tar', 'tgz'].includes(ext) || mime.includes('zip')) return 'i-lucide-file-archive'
  if (['xls', 'xlsx', 'csv', 'ods', 'numbers'].includes(ext)) return 'i-lucide-file-spreadsheet'
  if (mime === 'message/rfc822' || ext === 'eml') return 'i-lucide-mail'
  return 'i-lucide-file'
}

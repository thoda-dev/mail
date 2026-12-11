import { describe, expect, it } from 'vitest'
import { attachmentIcon, formatSize } from '../app/utils/attachment'

describe('pièces jointes', () => {
  it('affichent leur taille', () => {
    expect(formatSize(850)).toBe('850 o')
    expect(formatSize(12 * 1024)).toBe('12 Ko')
    expect(formatSize(1.44 * 1024 * 1024)).toBe('1,4 Mo')
    expect(formatSize(25 * 1024 * 1024)).toBe('25 Mo')
    expect(formatSize(3 * 1024 ** 3)).toBe('3 Go')
  })

  it('ont une icône selon leur type', () => {
    expect(attachmentIcon('image/png', 'a.png')).toBe('i-lucide-file-image')
    expect(attachmentIcon('application/octet-stream', 'devis.PDF')).toBe('i-lucide-file-text')
    expect(attachmentIcon('application/zip', 'a.zip')).toBe('i-lucide-file-archive')
    expect(attachmentIcon('message/rfc822', 'message-1.eml')).toBe('i-lucide-mail')
    expect(attachmentIcon('application/octet-stream', 'x')).toBe('i-lucide-file')
  })
})

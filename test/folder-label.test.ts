import { afterEach, describe, expect, it } from 'vitest'
import { setLang } from '../app/i18n'
import { folderLabel } from '../app/utils/folderLabel'

describe('badge de dossier', () => {
  afterEach(() => setLang('fr'))

  it('les dossiers spéciaux suivent la langue, les autres gardent leur nom', () => {
    expect(['Envoyés', 'Tous les messages', 'Projets', 'Inbox'].map(folderLabel)).toEqual(['Envoyés', 'Tous les messages', 'Projets', 'Inbox'])
    setLang('en')
    expect(['Envoyés', 'Tous les messages', 'Projets', 'Inbox'].map(folderLabel)).toEqual(['Sent', 'All Mail', 'Projets', 'Inbox'])
  })

  it('un dossier nommé comme une propriété d’objet garde son nom', () => {
    expect(['constructor', 'toString', '__proto__', 'hasOwnProperty'].map(folderLabel)).toEqual(['constructor', 'toString', '__proto__', 'hasOwnProperty'])
  })
})

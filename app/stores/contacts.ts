import { computed, ref } from 'vue'
import { defineStore } from 'pinia'
import { commands } from '~/bindings'
import type { Contact } from '~/bindings'

/** Carnet d'adresses, relu après chaque changement. */
export const useContactsStore = defineStore('contacts', () => {
  const list = ref<Contact[]>([])
  const saved = computed(() => new Set(list.value.flatMap(c => c.emails)))

  async function load() {
    list.value = await commands.listContacts()
  }

  function isSaved(email: string) {
    return saved.value.has(email.trim().toLowerCase())
  }

  /** Enregistre une personne vue dans un message. */
  async function saveAddress(name: string | null, email: string) {
    await commands.saveContactAddress(name, email)
    await load()
  }

  async function save(id: number | null, name: string, emails: string[]) {
    await commands.saveContact(id, name, emails)
    await load()
  }

  async function remove(id: number) {
    await commands.deleteContact(id)
    await load()
  }

  return { list, load, isSaved, saveAddress, save, remove }
})

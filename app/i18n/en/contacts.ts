import type fr from '../fr/contacts'
import type { Messages } from '../types'

export default {
  title: 'Contacts',
  description: 'Suggested first when you type a recipient. People you’ve already written to are suggested too, even if they’re not here.',
  name: 'Name',
  namePlaceholder: 'Julien Martin',
  addresses: 'Email addresses',
  addressesPlaceholder: '{\'julien@example.com\'}',
  invalid: 'Check this address: {list}',
  search: 'Search contacts',
  noMatch: 'No matching contacts.',
  empty: 'No contacts yet. Save someone from the “…” menu of one of their messages, or create one here.',
  edit: 'Edit {name}',
  delete: 'Delete {name}',
  deleteTitle: 'Delete {name}?',
  deleteDescription: 'They’re removed from your contacts. Their messages stay where they are, and their addresses are still suggested if you’ve already written to them.',
  loadFailed: 'Contacts unavailable',
  saveFailed: 'Couldn’t save the contact',
  deleteFailed: 'Couldn’t delete the contact',
} satisfies Messages<typeof fr>

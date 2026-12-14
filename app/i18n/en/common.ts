import type fr from '../fr/common'
import type { Messages } from '../types'

export default {
  cancel: 'Cancel',
  save: 'Save',
  delete: 'Delete',
  remove: 'Remove',
  add: 'Add',
  close: 'Close',
  retry: 'Retry',
  edit: 'Edit',
  new: 'New',
  search: 'Search',
  all: 'All',
  none: 'None',
  displayName: 'Display name',
  folderBadges: {
    sent: 'Sent',
    drafts: 'Drafts',
    trash: 'Trash',
    junk: 'Spam',
    archive: 'Archive',
    all: 'All Mail',
  },
  folders: {
    inbox: 'Inbox',
    sent: 'Sent',
    drafts: 'Drafts',
    archive: 'Archive',
    junk: 'Spam',
    trash: 'Trash',
  },
} satisfies Messages<typeof fr>

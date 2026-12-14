import type { Messages } from '../types'
import type fr from '../fr/list'

/** Mail list. */
export default {
  yesterday: 'Yesterday',
  sections: {
    unread: 'Unread',
    read: 'Read',
  },
  row: {
    toRecipients: 'To {recipients}',
    noRecipient: 'No recipient',
    fold: 'Collapse thread',
    unfold: 'Expand thread',
    unread: 'Unread',
    attachments: 'Attachments',
    me: 'me',
  },
  empty: {
    noAccountTitle: 'No account yet',
    noAccountText: 'Add an address and its password: Thoda Mail finds the settings and downloads your messages, newest first.',
    addAccount: 'Add an account',
    demo: 'Or explore the interface with demo data',
    syncing: 'Syncing {accounts}…',
    unread: 'Nothing unread in the accounts shown.',
    drafts: 'No drafts in the accounts shown. What you write is saved here automatically, on the server.',
    sent: 'No sent messages in the accounts shown.',
    all: 'No messages in the accounts shown.',
  },
} satisfies Messages<typeof fr>

-- En-tête Reply-To, pour répondre au bon destinataire. NULL : pas encore relevé (message synchronisé avant cette migration).
ALTER TABLE messages ADD COLUMN reply_to_json TEXT;

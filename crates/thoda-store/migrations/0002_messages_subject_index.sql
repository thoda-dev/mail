-- Repli du threading par objet : il cherche désormais dans les messages (lot en cours
-- compris) et non plus dans les agrégats des fils, recalculés seulement en fin de lot.
CREATE INDEX messages_subject ON messages (account_id, subject_norm, date);
DROP INDEX threads_subject;

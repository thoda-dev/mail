-- Seules les images assez petites pour être incluses dans le corps (2 Mo) y sont affichées : les autres fichiers cités par `cid:` redeviennent des pièces jointes à ouvrir.
UPDATE attachments SET is_inline = 0 WHERE is_inline = 1 AND (mime NOT LIKE 'image/%' OR size > 2097152);
UPDATE messages SET has_attachments = 1 WHERE id IN (SELECT message_id FROM attachments WHERE is_inline = 0);

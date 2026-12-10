-- Corps rangés avant l'intégration des images `cid:` dans le HTML : retéléchargés à leur prochaine ouverture, affichés tels quels en attendant.
UPDATE messages SET fetch_state = 'headers'
WHERE id IN (SELECT message_id FROM message_bodies WHERE html_raw LIKE '%cid:%');

-- Who wrote it, as it is shown. What has none is never taken for the user's words.
ALTER TABLE agents_messages ADD COLUMN sender TEXT;
UPDATE agents_messages SET sender = CASE
    WHEN approval IS NOT NULL OR about IS NOT NULL THEN json_object('kind', 'huxflux')
    WHEN connection IS NOT NULL THEN json_object('kind', 'bot', 'id', connection,
        'name', 'an outside agent', 'system', NULL, 'picture', NULL)
    WHEN author IS NOT NULL THEN json_object('kind', 'worker', 'agent', author)
    ELSE json_object('kind', 'user')
END;

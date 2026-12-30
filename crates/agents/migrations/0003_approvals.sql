-- Set when the hub wrote the message, to pass on the user's answer to this request.
ALTER TABLE agents_messages ADD COLUMN approval TEXT;

-- Set when the hub wrote the message to pass on news, such as `pull:pul_…` for a pull request.
ALTER TABLE agents_messages ADD COLUMN about TEXT;

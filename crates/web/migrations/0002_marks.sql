-- Of the whole content of a command, so a plain one would let somebody try out what secret it had.
UPDATE web_replies SET fingerprint = mark(fingerprint);

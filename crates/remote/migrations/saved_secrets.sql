SELECT unseal(token, 'relay-token') FROM remote_relay
UNION ALL SELECT unseal(refresh, 'relay-refresh') FROM remote_relay
UNION ALL SELECT unseal(refresh, 'ended') FROM remote_ended
UNION ALL SELECT unseal(account, 'outside-account') FROM remote_outside
UNION ALL SELECT unseal(key, serial) FROM remote_certificates;

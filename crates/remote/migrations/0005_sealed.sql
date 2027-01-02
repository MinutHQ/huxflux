UPDATE remote_relay SET token = seal(token, 'relay-token'), refresh = seal(refresh, 'relay-refresh');
UPDATE remote_ended SET refresh = seal(refresh, 'ended');
UPDATE remote_outside SET account = seal(account, 'outside-account');
UPDATE remote_certificates SET key = seal(key, serial);

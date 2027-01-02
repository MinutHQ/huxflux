-- An address lets anyone who has it send notifications there.
UPDATE notifications_devices SET address = seal(address, id);

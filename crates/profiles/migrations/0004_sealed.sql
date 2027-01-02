UPDATE profiles_credentials SET secret = seal(secret, id);

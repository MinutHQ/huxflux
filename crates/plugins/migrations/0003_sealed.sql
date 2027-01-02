UPDATE plugins_secrets SET value = seal(value, plugin || ':' || name);

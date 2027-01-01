SELECT unseal(url, request || ':' || id) FROM connections_callbacks
UNION ALL SELECT unseal(proof, request || ':' || id) FROM connections_callbacks
UNION ALL SELECT unseal(url, id) FROM connections_webhooks
UNION ALL SELECT unseal(secrets, id) FROM connections_webhooks;

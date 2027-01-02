UPDATE connections_callbacks SET url = seal(url, request || ':' || id), proof = seal(proof, request || ':' || id);

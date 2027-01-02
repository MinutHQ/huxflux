import { test } from "vitest"

import { serverTests } from "../src/testing/index.ts"
import { server } from "./server.ts"

for (const { name, skip, run } of await serverTests(server)) test.skipIf(skip !== undefined)(name, run)

#!/usr/bin/env node
import { main } from "../lib/launcher.mjs";

main().catch((e) => {
  process.stderr.write(`mosio: ${e?.stack ?? e}\n`);
  process.exit(1);
});

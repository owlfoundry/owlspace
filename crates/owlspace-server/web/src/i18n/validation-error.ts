import { en } from "./en.ts";
import type { StaticKey } from "./translate.ts";

export class ValidationError extends Error {
  readonly key: StaticKey;

  constructor(key: StaticKey) {
    super(en[key]);
    this.key = key;
  }
}

import { en } from "./en.ts";
import type { Key } from "./translate.ts";

export class ValidationError extends Error {
  readonly key: Extract<Key, `validation.${string}`>;

  constructor(key: Extract<Key, `validation.${string}`>) {
    super(en[key]);
    this.key = key;
  }
}

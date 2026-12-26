import { defaultTranslation, type StaticKey } from "./translate.ts";

export class ValidationError extends Error {
  readonly key: StaticKey;

  constructor(key: StaticKey) {
    super(defaultTranslation(key));
    this.key = key;
  }
}

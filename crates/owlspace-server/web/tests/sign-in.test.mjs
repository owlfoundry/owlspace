import assert from "node:assert/strict";
import { readFile, readdir } from "node:fs/promises";
import { test } from "node:test";
import { URL } from "node:url";
import {
  owlAuthChoices,
  owlAuthLoginBody,
  providerBrand,
} from "../src/api/sign-in.ts";

const config = {
  providers: [
    { key: "gh-test", display_name: "GitHub", kind: "github" },
    {
      key: "google-main",
      display_name: "Google",
      kind: "oidc",
      brand: "Google",
    },
    { key: "feishu-main", display_name: "Feishu", kind: "feishu" },
    {
      key: "workplace",
      display_name: "Studio SSO",
      kind: "oidc",
      brand: "https://example.com/logo.svg",
    },
  ],
  email_proof_modes: ["otp", "magic_link"],
};

test("OwlAuth preserves provider order and selects only supported local brands", () => {
  const { providers, hasEmail, useHostedFallback } = owlAuthChoices(config);
  assert.deepEqual(
    providers.map(({ key, brand }) => [key, brand]),
    [
      ["gh-test", "github"],
      ["google-main", "google"],
      ["feishu-main", "feishu"],
      ["workplace", "sso"],
    ],
  );
  assert.equal(providerBrand({ kind: "feishu", brand: "lark" }), "lark");
  assert.equal(providers.at(-1).name, "Studio SSO");
  assert.equal(hasEmail, true);
  assert.equal(useHostedFallback, false);
  assert.deepEqual(owlAuthChoices(), {
    providers: [],
    hasEmail: false,
    useHostedFallback: true,
  });
  assert.equal(
    owlAuthChoices({ providers: [], email_proof_modes: ["otp"] })
      .useHostedFallback,
    false,
  );
});

test("direct login forwards locale, optional provider and only relative server continuation", () => {
  assert.deepEqual(
    owlAuthLoginBody(
      new URL("https://local.test/ui/oauth/authorize?state=st#discard"),
      "workplace",
      "zh-Hans",
    ),
    {
      return_to: "/ui/oauth/authorize?state=st",
      provider_key: "workplace",
      ui_locale: "zh-Hans",
    },
  );
  assert.deepEqual(owlAuthLoginBody(null, undefined, "en"), {
    return_to: null,
    ui_locale: "en",
  });
});

test("production source contains no password step-up instructions or endpoint", async () => {
  const root = new URL("../src/", import.meta.url);
  const paths = await readdir(root, { recursive: true });
  for (const path of paths.filter((entry) => /\.(?:ts|tsx)$/.test(entry))) {
    assert.doesNotMatch(
      await readFile(new URL(path, root), "utf8"),
      /confirm-password|PasswordConfirmation|Confirm your password|step_up/u,
      path,
    );
  }
});

import { Children, type ReactNode } from "react";
import Markdown from "react-markdown";
import { Link } from "react-router";
import { basePath, type Schema } from "../api/session";
import { FragmentLink } from "./FragmentLink";

type Linked = Pick<Schema<"LinkedCard">, "card_id" | "card_number" | "title">;

export function SafeMarkdown({
  body,
  linked = [],
  cardLink,
}: {
  body: string;
  linked?: Linked[];
  cardLink?: (_id: string) => string;
}) {
  const chip = (card: Linked, key?: number) =>
    cardLink ? (
      <Link
        key={key}
        className="inline-card-link"
        to={cardLink(card.card_id)}
        title={card.title}
      >
        <bdi dir="ltr">#{card.card_number}</bdi>
      </Link>
    ) : null;
  function fromHref(value: string) {
    try {
      const url = new URL(value, location.origin);
      if (
        url.origin !== location.origin ||
        !url.pathname.startsWith(basePath) ||
        !cardLink
      )
        return undefined;
      return linked.find((card) => {
        const path = new URL(
          `${basePath}${cardLink(card.card_id).replace(/^\//, "")}`,
          location.origin,
        ).pathname;
        return (
          url.pathname === path ||
          url.pathname ===
            path.replace(/[^/]+$/, `by-number/${card.card_number}`)
        );
      });
    } catch {
      return undefined;
    }
  }
  function text(children: ReactNode) {
    return Children.map(children, (child) =>
      typeof child === "string" && linked.length
        ? child
            .split(
              /(https?:\/\/[^\s<>()]+|(?<![\p{L}\p{N}_])#[1-9]\d*(?![\p{L}\p{N}_]))/gu,
            )
            .map((part, index) => {
              const suffix = part.match(/[.,;!?]+$/)?.[0] ?? "";
              const match = part.startsWith("#")
                ? linked.find((card) => `#${card.card_number}` === part)
                : fromHref(part.slice(0, part.length - suffix.length));
              return match ? (
                <span key={index}>
                  {chip(match)}
                  {suffix}
                </span>
              ) : (
                part
              );
            })
        : child,
    );
  }
  return (
    <div className="safe-markdown">
      <Markdown
        skipHtml
        urlTransform={(value) => {
          try {
            return ["http:", "https:", "mailto:"].includes(
              new URL(value, location.origin).protocol,
            )
              ? value
              : "";
          } catch {
            return "";
          }
        }}
        components={{
          img: ({ alt }) => (alt ? <span>{alt}</span> : null),
          a: ({ href, children }) => {
            const linkedCard = fromHref(href ?? "");
            return linkedCard ? (
              chip(linkedCard)
            ) : href ? (
              <FragmentLink href={href} rel="noreferrer">
                {children}
              </FragmentLink>
            ) : (
              <span>{children}</span>
            );
          },
          p: ({ children }) => <p>{text(children)}</p>,
          li: ({ children }) => <li>{text(children)}</li>,
          strong: ({ children }) => <strong>{text(children)}</strong>,
          em: ({ children }) => <em>{text(children)}</em>,
        }}
      >
        {body}
      </Markdown>
    </div>
  );
}

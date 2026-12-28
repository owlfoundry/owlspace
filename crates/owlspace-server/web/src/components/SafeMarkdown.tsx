import { Tooltip } from "./ui/Tooltip";
import { Children, type ReactNode } from "react";
import Markdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { Link } from "react-router";
import { basePath, type Schema } from "../api/session";
import { FragmentLink } from "./FragmentLink";

type Linked = Pick<Schema<"LinkedCard">, "card_id" | "card_number" | "title">;

export function SafeMarkdown({
  body,
  linked = [],
  cardLink,
  cardLinkState,
}: {
  body: string;
  linked?: Linked[];
  cardLink?: (_id: string) => string;
  cardLinkState?: unknown;
}) {
  const chip = (card: Linked, hash = "") =>
    cardLink ? (
      <Tooltip text={card.title} describe>
        <Link
          className="inline-card-link"
          to={`${cardLink(card.card_id)}${hash}`}
          state={cardLinkState}
        >
          <bdi dir="ltr">#{card.card_number}</bdi>
        </Link>
      </Tooltip>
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
              const href = part.slice(0, part.length - suffix.length);
              const match = part.startsWith("#")
                ? linked.find((card) => `#${card.card_number}` === part)
                : fromHref(href);
              return match ? (
                <span key={index}>
                  {chip(
                    match,
                    part.startsWith("#")
                      ? ""
                      : new URL(href, location.origin).hash,
                  )}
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
        remarkPlugins={[[remarkGfm, { singleTilde: false }]]}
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
              chip(linkedCard, new URL(href ?? "", location.origin).hash)
            ) : href ? (
              <FragmentLink href={href} rel="noreferrer">
                {children}
              </FragmentLink>
            ) : (
              <span>{children}</span>
            );
          },
          p: ({ children }) => <p>{text(children)}</p>,
          li: ({ className, children }) => (
            <li className={className}>{text(children)}</li>
          ),
          strong: ({ children }) => <strong>{text(children)}</strong>,
          em: ({ children }) => <em>{text(children)}</em>,
          del: ({ children }) => <del>{text(children)}</del>,
          blockquote: ({ children }) => (
            <blockquote>{text(children)}</blockquote>
          ),
          h1: ({ children }) => <h1>{text(children)}</h1>,
          h2: ({ children }) => <h2>{text(children)}</h2>,
          h3: ({ children }) => <h3>{text(children)}</h3>,
          h4: ({ children }) => <h4>{text(children)}</h4>,
          h5: ({ children }) => <h5>{text(children)}</h5>,
          h6: ({ children }) => <h6>{text(children)}</h6>,
          table: ({ children }) => (
            <div className="safe-markdown-table">
              <table>{children}</table>
            </div>
          ),
          th: ({ style, children }) => (
            <th data-align={style?.textAlign}>{text(children)}</th>
          ),
          td: ({ style, children }) => (
            <td data-align={style?.textAlign}>{text(children)}</td>
          ),
        }}
      >
        {body}
      </Markdown>
    </div>
  );
}

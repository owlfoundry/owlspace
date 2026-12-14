import { type ReactNode } from "react";
import { useLocation, useNavigate } from "react-router";

export function FragmentLink({
  href,
  rel,
  children,
}: {
  href: string;
  rel?: string;
  children: ReactNode;
}) {
  const { pathname, search } = useLocation();
  const navigate = useNavigate();
  return (
    <a
      href={href}
      rel={rel}
      onClick={(event) => {
        if (
          event.button !== 0 ||
          event.altKey ||
          event.ctrlKey ||
          event.metaKey ||
          event.shiftKey
        )
          return;
        const url = new URL(event.currentTarget.href);
        if (
          !url.hash ||
          url.origin !== location.origin ||
          url.pathname !== location.pathname ||
          url.search !== location.search
        )
          return;
        // Same-document links need a router history index for later POP blocking.
        event.preventDefault();
        void navigate({ pathname, search, hash: url.hash });
        let id = url.hash.slice(1);
        try {
          id = decodeURIComponent(id);
        } catch {
          // Use the literal ID if the fragment is not valid UTF-8.
        }
        document.getElementById(id)?.scrollIntoView();
      }}
    >
      {children}
    </a>
  );
}

import ReactMarkdown from "react-markdown";
import rehypeSanitize, { defaultSchema } from "rehype-sanitize";

const SCHEMA = {
  ...defaultSchema,
  tagNames: [
    ...(defaultSchema.tagNames ?? []),
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "pre",
    "code",
    "ul",
    "ol",
    "li",
    "blockquote",
    "a",
    "p",
    "strong",
    "em",
    "br",
    "hr",
  ],
  attributes: {
    ...defaultSchema.attributes,
    a: ["href", "title", "rel", "target"],
    code: ["className"],
    pre: [],
  },
  protocols: {
    ...defaultSchema.protocols,
    href: ["http", "https", "mailto"],
  },
};

function sanitizeHref(href: string | undefined): string | undefined {
  if (!href) return undefined;
  const trimmed = href.trim();
  if (!trimmed) return undefined;
  if (trimmed.startsWith("/") || trimmed.startsWith("#")) return trimmed;
  const lower = trimmed.toLowerCase();
  if (
    lower.startsWith("https:") ||
    lower.startsWith("http:") ||
    lower.startsWith("mailto:")
  ) {
    return trimmed;
  }
  return undefined;
}

export type MarkdownMessageProps = {
  text: string;
};

/** Keep raw HTML tags as visible text; never feed them to the HTML pipeline. */
export function escapeRawHtmlTags(text: string): string {
  return text.replace(/<\/?[a-zA-Z][^>]*>/g, (tag) =>
    tag.replace(/</g, "&lt;").replace(/>/g, "&gt;"),
  );
}

export function MarkdownMessage({ text }: MarkdownMessageProps) {
  const safeText = escapeRawHtmlTags(text);
  return (
    <div data-testid="assistant-markdown" className="assistant-markdown">
      <ReactMarkdown
        rehypePlugins={[[rehypeSanitize, SCHEMA]]}
        components={{
          a: ({ href, children, ...rest }) => {
            const safe = sanitizeHref(href);
            if (!safe) {
              return <span {...rest}>{children}</span>;
            }
            const external = /^https?:/i.test(safe);
            return (
              <a
                {...rest}
                href={safe}
                rel={external ? "noreferrer noopener" : undefined}
                target={external ? "_blank" : undefined}
              >
                {children}
              </a>
            );
          },
        }}
      >
        {safeText}
      </ReactMarkdown>
    </div>
  );
}

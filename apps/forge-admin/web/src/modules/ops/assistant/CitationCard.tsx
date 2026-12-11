import { Typography } from "antd";
import { Link } from "react-router";
import type { AssistantCitation } from "./types";

export type CitationCardProps = {
  citation: AssistantCitation;
  headingFallback: string;
};

export function CitationCard({ citation, headingFallback }: CitationCardProps) {
  const title = citation.heading?.trim() || headingFallback;
  const href = `/ops/kb?path=${encodeURIComponent(citation.path)}`;
  return (
    <div
      data-testid="assistant-citation-card"
      style={{
        borderLeft: "3px solid rgba(0,0,0,0.15)",
        paddingLeft: 8,
        marginTop: 6,
      }}
    >
      <Link to={href}>{citation.path}</Link>
      <Typography.Text type="secondary" style={{ display: "block", fontSize: 12 }}>
        {title} · v{citation.version.slice(0, 8)}
      </Typography.Text>
      <Typography.Paragraph
        style={{ marginBottom: 0, whiteSpace: "pre-wrap" }}
        ellipsis={{ rows: 3 }}
      >
        {citation.snippet}
      </Typography.Paragraph>
    </div>
  );
}

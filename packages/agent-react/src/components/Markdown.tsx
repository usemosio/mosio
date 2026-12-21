/**
 * Agent text is untrusted. Rendered with react-markdown (raw HTML is never parsed) + rehype-sanitize (GitHub
 * schema), links limited to https/mailto and opened with rel=noopener, and no remote images (an image becomes its
 * alt text) so model output cannot make the Studio load arbitrary URLs.
 */
import { memo } from "react";
import ReactMarkdown, { type Components } from "react-markdown";
import rehypeSanitize from "rehype-sanitize";
import remarkGfm from "remark-gfm";

export function safeUrl(url: string): string {
  try {
    const u = new URL(url);
    return u.protocol === "https:" || u.protocol === "mailto:" ? u.toString() : "";
  } catch {
    return "";
  }
}

const components: Components = {
  a: ({ href, children }) => {
    const h = safeUrl(href ?? "");
    return h ? (
      <a href={h} target="_blank" rel="noopener noreferrer nofollow">
        {children}
      </a>
    ) : (
      <span>{children}</span>
    );
  },
  img: ({ alt }) => <span>{alt ? `[${alt}]` : ""}</span>,
};

export const Markdown = memo(function Markdown({ text }: { text: string }) {
  return (
    <div className="mosio-agent-md">
      <ReactMarkdown remarkPlugins={[remarkGfm]} rehypePlugins={[rehypeSanitize]} components={components} urlTransform={(u) => safeUrl(u) || "#"} skipHtml>
        {text}
      </ReactMarkdown>
    </div>
  );
});

import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { CopyablePre } from "./CopyablePre";
import { MarkdownImage, MarkdownLink, urlTransform } from "./MarkdownImage";
import classes from "./sessions.module.css";

const MARKDOWN_COMPONENTS = { pre: CopyablePre, img: MarkdownImage, a: MarkdownLink };

/**
 * GitHub-flavored Markdown as shown in the chat (Claude's replies, Markdown files in the viewer);
 * code blocks get a copy button and file images/links are read through the chat (`MarkdownSession`).
 */
export function Markdown({ text, muted = false }: { text: string; muted?: boolean }) {
  return (
    <div className={`${classes.markdown} ${muted ? classes.markdownMuted : ""} selectable`}>
      <ReactMarkdown remarkPlugins={[remarkGfm]} components={MARKDOWN_COMPONENTS} urlTransform={urlTransform}>
        {text}
      </ReactMarkdown>
    </div>
  );
}

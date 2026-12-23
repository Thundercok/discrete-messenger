import { useRef, useState, type KeyboardEvent, type ReactNode } from 'react';
import './codeCover.css';
import {
  COVER_FILES_BY_ID,
  COVER_TREE,
  INITIAL_OPEN_TABS,
  type CoverFile,
  type CoverLanguage,
  type CoverTreeNode,
} from './codeCoverData';

export interface CodeCoverProps {
  title: string;
  status: string;
  onStatusClick?: () => void;
  onSettingsClick?: () => void;
}

const TS_KEYWORDS = new Set([
  'as',
  'boolean',
  'case',
  'const',
  'continue',
  'default',
  'else',
  'export',
  'false',
  'for',
  'from',
  'function',
  'if',
  'import',
  'interface',
  'let',
  'new',
  'null',
  'number',
  'of',
  'readonly',
  'return',
  'string',
  'switch',
  'throw',
  'true',
  'type',
  'undefined',
  'void',
]);

const SQL_KEYWORDS = new Set([
  'ALL',
  'AND',
  'AS',
  'ASC',
  'BETWEEN',
  'BIGINT',
  'BOOLEAN',
  'BY',
  'CASE',
  'CHECK',
  'COALESCE',
  'COUNT',
  'CREATE',
  'DATE',
  'DEFAULT',
  'DESC',
  'ELSE',
  'END',
  'FALSE',
  'FOREIGN',
  'FROM',
  'GROUP',
  'HAVING',
  'IN',
  'INDEX',
  'INNER',
  'INSERT',
  'INTEGER',
  'INTO',
  'IS',
  'JOIN',
  'KEY',
  'LEFT',
  'NOT',
  'NULL',
  'NUMERIC',
  'ON',
  'OR',
  'ORDER',
  'PRIMARY',
  'REFERENCES',
  'SELECT',
  'SET',
  'SUM',
  'TABLE',
  'TEXT',
  'THEN',
  'TIMESTAMP',
  'TRUE',
  'UNION',
  'UNIQUE',
  'UPDATE',
  'VALUES',
  'VIEW',
  'WHEN',
  'WHERE',
  'WITH',
]);

const TS_TOKEN_RE =
  /(\/\/.*$|'(?:\\.|[^'\\])*'|"(?:\\.|[^"\\])*"|`(?:\\.|[^`\\])*`|\b\d+(?:_\d+)*(?:\.\d+)?\b|\b[A-Za-z_][A-Za-z0-9_]*\b|[{}()[\].,:;?+-/*=<>!&|]+)/gm;

const SQL_TOKEN_RE =
  /(--.*$|'(?:''|[^'])*'|\b\d+(?:\.\d+)?\b|\b[A-Za-z_][A-Za-z0-9_]*\b|[(),.;=*<>+-]+)/gm;

const JSON_TOKEN_RE =
  /("(?:\\.|[^"\\])*"\s*:|"(?:\\.|[^"\\])*"|\b(?:true|false|null)\b|-?\d+(?:\.\d+)?|[{}[\],:])/g;

function tokenizeTsLine(line: string): ReactNode[] {
  const out: ReactNode[] = [];
  let cursor = 0;
  let key = 0;

  TS_TOKEN_RE.lastIndex = 0;
  let match = TS_TOKEN_RE.exec(line);
  while (match !== null) {
    const start = match.index;
    const text = match[0];
    if (start > cursor) {
      out.push(line.slice(cursor, start));
    }

    let cls: string | null = null;
    if (text.startsWith('//')) {
      cls = 'cc-tok-comment';
    } else if (
      text.startsWith("'") ||
      text.startsWith('"') ||
      text.startsWith('`')
    ) {
      cls = 'cc-tok-string';
    } else if (/^\d/.test(text)) {
      cls = 'cc-tok-number';
    } else if (/^[A-Za-z_]/.test(text)) {
      if (TS_KEYWORDS.has(text)) {
        cls = 'cc-tok-keyword';
      } else if (/^[A-Z][A-Za-z0-9_]*$/.test(text)) {
        cls = 'cc-tok-type';
      }
    } else {
      cls = 'cc-tok-punct';
    }

    if (cls) {
      out.push(
        <span key={key++} className={cls}>
          {text}
        </span>,
      );
    } else {
      out.push(text);
    }

    cursor = start + text.length;
    match = TS_TOKEN_RE.exec(line);
  }

  if (cursor < line.length) {
    out.push(line.slice(cursor));
  }
  return out;
}

function tokenizeSqlLine(line: string): ReactNode[] {
  const out: ReactNode[] = [];
  let cursor = 0;
  let key = 0;

  SQL_TOKEN_RE.lastIndex = 0;
  let match = SQL_TOKEN_RE.exec(line);
  while (match !== null) {
    const start = match.index;
    const text = match[0];
    if (start > cursor) {
      out.push(line.slice(cursor, start));
    }

    let cls: string | null = null;
    if (text.startsWith('--')) {
      cls = 'cc-tok-comment';
    } else if (text.startsWith("'")) {
      cls = 'cc-tok-string';
    } else if (/^\d/.test(text)) {
      cls = 'cc-tok-number';
    } else if (/^[A-Za-z_]/.test(text)) {
      if (SQL_KEYWORDS.has(text.toUpperCase())) {
        cls = 'cc-tok-keyword';
      }
    } else {
      cls = 'cc-tok-punct';
    }

    if (cls) {
      out.push(
        <span key={key++} className={cls}>
          {text}
        </span>,
      );
    } else {
      out.push(text);
    }

    cursor = start + text.length;
    match = SQL_TOKEN_RE.exec(line);
  }

  if (cursor < line.length) {
    out.push(line.slice(cursor));
  }
  return out;
}

function tokenizeJsonLine(line: string): ReactNode[] {
  const out: ReactNode[] = [];
  let cursor = 0;
  let key = 0;

  JSON_TOKEN_RE.lastIndex = 0;
  let match = JSON_TOKEN_RE.exec(line);
  while (match !== null) {
    const start = match.index;
    const text = match[0];
    if (start > cursor) {
      out.push(line.slice(cursor, start));
    }

    if (text.startsWith('"') && text.endsWith(':')) {
      const colonIdx = text.lastIndexOf(':');
      out.push(
        <span key={key++} className="cc-tok-key">
          {text.slice(0, colonIdx)}
        </span>,
      );
      out.push(
        <span key={key++} className="cc-tok-punct">
          {text.slice(colonIdx)}
        </span>,
      );
    } else if (text.startsWith('"')) {
      out.push(
        <span key={key++} className="cc-tok-string">
          {text}
        </span>,
      );
    } else if (text === 'true' || text === 'false' || text === 'null') {
      out.push(
        <span key={key++} className="cc-tok-keyword">
          {text}
        </span>,
      );
    } else if (/^-?\d/.test(text)) {
      out.push(
        <span key={key++} className="cc-tok-number">
          {text}
        </span>,
      );
    } else {
      out.push(
        <span key={key++} className="cc-tok-punct">
          {text}
        </span>,
      );
    }

    cursor = start + text.length;
    match = JSON_TOKEN_RE.exec(line);
  }

  if (cursor < line.length) {
    out.push(line.slice(cursor));
  }
  return out;
}

function tokenizeMarkdownInline(text: string): ReactNode[] {
  const out: ReactNode[] = [];
  const re = /(`[^`]+`|\|)/g;
  let cursor = 0;
  let key = 0;
  let match = re.exec(text);

  while (match !== null) {
    const start = match.index;
    const token = match[0];
    if (start > cursor) {
      out.push(text.slice(cursor, start));
    }
    if (token === '|') {
      out.push(
        <span key={`md-i-${key++}`} className="cc-tok-punct">
          {token}
        </span>,
      );
    } else {
      out.push(
        <span key={`md-i-${key++}`} className="cc-tok-code">
          {token}
        </span>,
      );
    }
    cursor = start + token.length;
    match = re.exec(text);
  }

  if (cursor < text.length) {
    out.push(text.slice(cursor));
  }
  return out;
}

function tokenizeMarkdownLine(line: string): ReactNode[] {
  if (/^#{1,6}\s/.test(line)) {
    return [
      <span key="md-h" className="cc-tok-heading">
        {line}
      </span>,
    ];
  }
  if (line.startsWith('> ')) {
    return [
      <span key="md-q" className="cc-tok-comment">
        {line}
      </span>,
    ];
  }
  const bulletMatch = /^(\s*(?:-|\d+\.)\s)(.*)$/.exec(line);
  if (bulletMatch) {
    return [
      <span key="md-b" className="cc-tok-keyword">
        {bulletMatch[1]}
      </span>,
      ...tokenizeMarkdownInline(bulletMatch[2]),
    ];
  }
  return tokenizeMarkdownInline(line);
}

function tokenizeLine(line: string, language: CoverLanguage): ReactNode[] {
  if (line.length === 0) return [' '];
  switch (language) {
    case 'TypeScript':
      return tokenizeTsLine(line);
    case 'SQL':
      return tokenizeSqlLine(line);
    case 'JSON':
      return tokenizeJsonLine(line);
    case 'Markdown':
      return tokenizeMarkdownLine(line);
  }
}

function fileIconClass(language: CoverLanguage): string {
  switch (language) {
    case 'TypeScript':
      return 'cc-tree-icon cc-tree-icon-ts';
    case 'SQL':
      return 'cc-tree-icon cc-tree-icon-sql';
    case 'JSON':
      return 'cc-tree-icon cc-tree-icon-json';
    case 'Markdown':
      return 'cc-tree-icon cc-tree-icon-md';
  }
}

function FilesIcon() {
  return (
    <svg
      width="20"
      height="20"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.6"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <path d="M14 3H7a2 2 0 0 0-2 2v12" />
      <path d="M10 7h7l3 3v10a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1V8a1 1 0 0 1 1-1Z" />
      <path d="M16 7v4h4" />
    </svg>
  );
}

function GearIcon() {
  return (
    <svg
      width="20"
      height="20"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.6"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <circle cx="12" cy="12" r="3" />
      <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33h.08a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82v.08a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1Z" />
    </svg>
  );
}

function ChevronIcon({ expanded }: { expanded: boolean }) {
  return (
    <svg
      width="12"
      height="12"
      viewBox="0 0 12 12"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.5"
      strokeLinecap="round"
      strokeLinejoin="round"
      className="cc-tree-icon"
      aria-hidden="true"
    >
      {expanded ? (
        <path d="M2.5 4.25 6 7.75l3.5-3.5" />
      ) : (
        <path d="M4.25 2.5 7.75 6l-3.5 3.5" />
      )}
    </svg>
  );
}

function FolderIcon() {
  return (
    <svg
      width="14"
      height="14"
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.3"
      strokeLinecap="round"
      strokeLinejoin="round"
      className="cc-tree-icon"
      aria-hidden="true"
    >
      <path d="M2 4.5A1.5 1.5 0 0 1 3.5 3H6l1.5 1.5h5A1.5 1.5 0 0 1 14 6v6a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 2 12V4.5Z" />
    </svg>
  );
}

function FileIcon({ className }: { className: string }) {
  return (
    <svg
      width="14"
      height="14"
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.3"
      strokeLinecap="round"
      strokeLinejoin="round"
      className={className}
      aria-hidden="true"
    >
      <path d="M4 2.5h5l3 3V13a.5.5 0 0 1-.5.5h-7A.5.5 0 0 1 4 13V2.5Z" />
      <path d="M9 2.5v3h3" />
    </svg>
  );
}

function CloseIcon() {
  return (
    <svg
      width="12"
      height="12"
      viewBox="0 0 12 12"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.5"
      strokeLinecap="round"
      aria-hidden="true"
    >
      <path d="M3 3l6 6M9 3 3 9" />
    </svg>
  );
}

export function CodeCover({
  title,
  status,
  onStatusClick,
  onSettingsClick,
}: CodeCoverProps) {
  const [explorerOpen, setExplorerOpen] = useState(true);
  const [collapsedFolders, setCollapsedFolders] = useState<
    Readonly<Record<string, boolean>>
  >({});
  const [openTabs, setOpenTabs] = useState<readonly string[]>(INITIAL_OPEN_TABS);
  const [activeFileId, setActiveFileId] = useState<string | null>(
    INITIAL_OPEN_TABS[0] ?? null,
  );
  const [lineByFile, setLineByFile] = useState<
    Readonly<Record<string, number>>
  >({});

  const editorRef = useRef<HTMLDivElement | null>(null);
  const lineRefs = useRef<Record<number, HTMLDivElement | null>>({});

  const activeFile: CoverFile | null =
    activeFileId !== null ? (COVER_FILES_BY_ID[activeFileId] ?? null) : null;
  const lines = activeFile ? activeFile.content.split('\n') : [];
  const rawLine = activeFile ? (lineByFile[activeFile.id] ?? 1) : 1;
  const activeLine =
    lines.length > 0 ? Math.min(Math.max(1, rawLine), lines.length) : 1;

  const setActiveFileLine = (fileId: string, nextLine: number) => {
    setLineByFile((prev) => ({ ...prev, [fileId]: nextLine }));
  };

  const handleToggleFolder = (folderId: string) => {
    setCollapsedFolders((prev) => ({
      ...prev,
      [folderId]: !prev[folderId],
    }));
  };

  const handleOpenFile = (fileId: string) => {
    setOpenTabs((prev) => (prev.includes(fileId) ? prev : [...prev, fileId]));
    setActiveFileId(fileId);
  };

  const handleCloseTab = (fileId: string) => {
    setOpenTabs((prev) => {
      const idx = prev.indexOf(fileId);
      if (idx === -1) return prev;
      const next = prev.filter((id) => id !== fileId);
      if (activeFileId === fileId) {
        const fallback = next[idx] ?? next[idx - 1] ?? null;
        setActiveFileId(fallback);
      }
      return next;
    });
  };

  const handleLineClick = (lineNumber: number) => {
    if (!activeFile) return;
    setActiveFileLine(activeFile.id, lineNumber);
    editorRef.current?.focus();
  };

  const handleEditorKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    // Host application owns Escape and all modified shortcuts.
    if (
      e.key === 'Escape' ||
      e.ctrlKey ||
      e.altKey ||
      e.shiftKey ||
      e.metaKey
    ) {
      return;
    }
    if (!activeFile || lines.length === 0) {
      return;
    }

    if (e.key === 'ArrowUp') {
      e.preventDefault();
      const nextLine = Math.max(1, activeLine - 1);
      setActiveFileLine(activeFile.id, nextLine);
      lineRefs.current[nextLine]?.scrollIntoView({ block: 'nearest' });
    } else if (e.key === 'ArrowDown') {
      e.preventDefault();
      const nextLine = Math.min(lines.length, activeLine + 1);
      setActiveFileLine(activeFile.id, nextLine);
      lineRefs.current[nextLine]?.scrollIntoView({ block: 'nearest' });
    }
  };

  const renderTreeNodes = (
    nodes: readonly CoverTreeNode[],
    depth: 0 | 1,
  ): ReactNode => {
    const depthClass = depth === 0 ? 'cc-tree-depth-0' : 'cc-tree-depth-1';

    return nodes.map((node) => {
      if (node.kind === 'folder') {
        const expanded = !collapsedFolders[node.id];
        return (
          <div key={node.id}>
            <button
              type="button"
              className={`cc-tree-row ${depthClass}`}
              aria-label={`Folder ${node.name}`}
              aria-expanded={expanded}
              onClick={() => handleToggleFolder(node.id)}
            >
              <ChevronIcon expanded={expanded} />
              <FolderIcon />
              <span className="cc-tree-label">{node.name}</span>
            </button>
            {expanded && renderTreeNodes(node.children, 1)}
          </div>
        );
      }

      const file = COVER_FILES_BY_ID[node.fileId];
      if (!file) return null;
      const isSelected = activeFileId === file.id;

      return (
        <button
          key={file.id}
          type="button"
          className={`cc-tree-row ${depthClass}${isSelected ? ' cc-tree-row-active' : ''}`}
          aria-label={file.path}
          aria-current={isSelected ? 'page' : undefined}
          onClick={() => handleOpenFile(file.id)}
        >
          <FileIcon className={fileIconClass(file.language)} />
          <span className="cc-tree-label">{file.name}</span>
        </button>
      );
    });
  };

  return (
    <div className="cc-root">
      <header className="cc-titlebar">
        <span className="cc-titlebar-text">{title}</span>
      </header>

      <div className="cc-workspace">
        <nav className="cc-activity" aria-label="Activity bar">
          <div className="cc-activity-group">
            <button
              type="button"
              className={`cc-activity-btn${explorerOpen ? ' cc-activity-btn-active' : ''}`}
              aria-label="Explorer"
              aria-pressed={explorerOpen}
              title="Explorer"
              onClick={() => setExplorerOpen((prev) => !prev)}
            >
              <FilesIcon />
            </button>
          </div>

          <div className="cc-activity-group">
            <button
              type="button"
              className="cc-activity-btn"
              aria-label="Settings"
              title="Settings"
              onClick={onSettingsClick}
            >
              <GearIcon />
            </button>
          </div>
        </nav>

        {explorerOpen && (
          <aside className="cc-explorer" aria-label="File explorer">
            <div className="cc-explorer-header">EXPLORER</div>
            <div className="cc-explorer-tree">
              {renderTreeNodes(COVER_TREE, 0)}
            </div>
          </aside>
        )}

        <section className="cc-main" aria-label="Code viewer">
          <div className="cc-tabs" role="tablist" aria-label="Open files">
            {openTabs.map((fileId) => {
              const file = COVER_FILES_BY_ID[fileId];
              if (!file) return null;
              const isActive = activeFileId === file.id;

              return (
                <div
                  key={file.id}
                  className={`cc-tab${isActive ? ' cc-tab-active' : ''}`}
                >
                  <button
                    type="button"
                    role="tab"
                    aria-label={file.name}
                    aria-selected={isActive}
                    className="cc-tab-select"
                    onClick={() => setActiveFileId(file.id)}
                  >
                    <FileIcon className={fileIconClass(file.language)} />
                    <span>{file.name}</span>
                  </button>
                  <button
                    type="button"
                    className="cc-tab-close"
                    aria-label={`Close ${file.name}`}
                    title={`Close ${file.name}`}
                    onClick={() => handleCloseTab(file.id)}
                  >
                    <CloseIcon />
                  </button>
                </div>
              );
            })}
          </div>

          {activeFile ? (
            <div
              ref={editorRef}
              className="cc-editor"
              tabIndex={0}
              role="region"
              aria-label={activeFile.path}
              onKeyDown={handleEditorKeyDown}
            >
              <div className="cc-code-lines">
                {lines.map((lineText, idx) => {
                  const lineNumber = idx + 1;
                  const isCurrent = lineNumber === activeLine;
                  return (
                    <div
                      key={lineNumber}
                      ref={(node) => {
                        lineRefs.current[lineNumber] = node;
                      }}
                      className={`cc-line${isCurrent ? ' cc-line-active' : ''}`}
                      onClick={() => handleLineClick(lineNumber)}
                    >
                      <span
                        className={`cc-gutter${isCurrent ? ' cc-gutter-active' : ''}`}
                        aria-hidden="true"
                      >
                        {lineNumber}
                      </span>
                      <span className="cc-code-cell">
                        {tokenizeLine(lineText, activeFile.language)}
                      </span>
                    </div>
                  );
                })}
              </div>
            </div>
          ) : (
            <div className="cc-empty" aria-label="Empty editor" />
          )}
        </section>
      </div>

      <footer className="cc-statusbar">
        <button
          type="button"
          className="cc-status-btn"
          aria-label={`Status: ${status}`}
          onClick={onStatusClick}
        >
          {status}
        </button>

        <div className="cc-status-right">
          <span className="cc-status-item">Ln {activeLine}, Col 1</span>
          <span className="cc-status-item">UTF-8</span>
          <span className="cc-status-item">
            {activeFile ? activeFile.language : 'Plain Text'}
          </span>
        </div>
      </footer>
    </div>
  );
}

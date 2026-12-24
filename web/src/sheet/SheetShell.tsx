import type { KeyboardEvent, MouseEvent, ReactNode, RefObject } from 'react';
import { isImeKey } from '../disguise/disguise';
import { icons } from './icons';
import './sheet.css';

export interface SheetTabItem {
  id: string;
  label: string;
  bold: boolean;
}

export interface SheetShellProps {
  title: string;
  nameBox: string;
  formula: string;
  formulaReadOnly?: boolean;
  formulaPlaceholder?: string;
  formulaInputRef?: RefObject<HTMLTextAreaElement | null>;
  onFormulaChange: (value: string) => void;
  onFormulaEnter: () => void;
  onFormulaEscape?: () => boolean;
  onFormulaBlur?: () => void;
  searchValue?: string;
  onSearchChange?: (value: string) => void;
  tabs: SheetTabItem[];
  activeTab: string;
  onTab: (id: string) => void;
  onTabContextMenu?: (tab: SheetTabItem, e: MouseEvent) => void;
  canTabPrev?: boolean;
  canTabNext?: boolean;
  onTabPrev?: () => void;
  onTabNext?: () => void;
  hasMoreTabs?: boolean;
  onMoreTabs?: () => void;
  status: string;
  statusText?: string | null;
  statusNotice?: string | null;
  statusActionLabel?: string;
  statusActionDisabled?: boolean;
  onStatusAction?: () => void;
  statusDismissLabel?: string;
  onStatusDismiss?: () => void;
  statusRight?: string;
  onStatusClick?: () => void;
  onSettingsClick?: () => void;
  children: ReactNode;
}

function SvgIcon({ svg }: { svg: string }) {
  return (
    <span
      className="sheet-icon"
      aria-hidden="true"
      dangerouslySetInnerHTML={{ __html: svg }}
    />
  );
}

const RIBBON_TABS = ['File', 'Home', 'Insert', 'Formulas', 'Data', 'View'];

export function SheetShell({
  title,
  nameBox,
  formula,
  formulaReadOnly = false,
  formulaPlaceholder,
  formulaInputRef,
  onFormulaChange,
  onFormulaEnter,
  onFormulaEscape,
  onFormulaBlur,
  searchValue,
  onSearchChange,
  tabs,
  activeTab,
  onTab,
  onTabContextMenu,
  canTabPrev = false,
  canTabNext = false,
  onTabPrev,
  onTabNext,
  hasMoreTabs = false,
  onMoreTabs,
  status,
  statusText,
  statusNotice,
  statusActionLabel,
  statusActionDisabled = false,
  onStatusAction,
  statusDismissLabel,
  onStatusDismiss,
  statusRight,
  onStatusClick,
  onSettingsClick,
  children,
}: SheetShellProps) {
  const lineCount = Math.min(4, Math.max(1, formula.split('\n').length));

  const handleFormulaKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (
      isImeKey({ isComposing: e.nativeEvent.isComposing, keyCode: e.keyCode })
    ) {
      return;
    }
    if (e.key === 'Enter' && !e.shiftKey) {
      e.preventDefault();
      if (!formulaReadOnly) {
        onFormulaEnter();
      }
      return;
    }
    if (e.key === 'Escape' && onFormulaEscape) {
      const handled = onFormulaEscape();
      if (handled) {
        e.preventDefault();
        e.stopPropagation();
      }
    }
  };

  const handleSearchKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === 'Escape' && searchValue && onSearchChange) {
      e.preventDefault();
      e.stopPropagation();
      onSearchChange('');
      e.currentTarget.blur();
    }
  };

  return (
    <div className="sheet-root">
      <header className="sheet-header">
        <div className="sheet-header-left">
          <div className="sheet-autosave" aria-hidden="true">
            <span>AutoSave</span>
            <span className="sheet-autosave-pill" />
          </div>
          <button
            type="button"
            className="sheet-header-btn"
            title="Save"
            aria-label="Save"
          >
            <SvgIcon svg={icons.save} />
          </button>
          <div className="sheet-header-title-wrap">
            <span className="sheet-header-title">{title}</span>
            <span className="sheet-header-saved">Saved</span>
          </div>
        </div>

        <div className="sheet-header-search">
          <SvgIcon svg={icons.search} />
          {onSearchChange ? (
            <>
              <input
                type="text"
                className="sheet-header-search-input"
                aria-label="Search sheet"
                placeholder="Search"
                value={searchValue ?? ''}
                onChange={(e) => onSearchChange(e.target.value)}
                onKeyDown={handleSearchKeyDown}
              />
              {searchValue && (
                <button
                  type="button"
                  className="sheet-header-search-clear"
                  aria-label="Clear search"
                  onClick={() => onSearchChange('')}
                >
                  ×
                </button>
              )}
            </>
          ) : (
            <span>Search</span>
          )}
        </div>

        <div className="sheet-header-right">
          <span className="sheet-share-btn" aria-hidden="true">
            Share
          </span>
          <button
            type="button"
            className="sheet-header-btn"
            title="Settings"
            aria-label="Settings"
            onClick={onSettingsClick}
          >
            <SvgIcon svg={icons.settings} />
          </button>
          <span className="sheet-avatar" aria-hidden="true">
            AC
          </span>
        </div>
      </header>

      <nav className="sheet-ribbon-tabs" aria-label="Ribbon tabs">
        {RIBBON_TABS.map((label) => (
          <button
            key={label}
            type="button"
            aria-label={label}
            className={`sheet-ribbon-tab${label === 'Home' ? ' active' : ''}`}
          >
            {label}
          </button>
        ))}
      </nav>

      <div className="sheet-ribbon-shell" aria-hidden="true">
        <div className="sheet-ribbon-body">
          <div className="sheet-ribbon-group" data-group="Clipboard">
            <span className="sheet-tool-btn">
              <SvgIcon svg={icons.undo} />
            </span>
            <span className="sheet-tool-btn">
              <SvgIcon svg={icons.redo} />
            </span>
            <span className="sheet-tool-btn">
              <SvgIcon svg={icons.paste} />
            </span>
            <span className="sheet-tool-btn">
              <SvgIcon svg={icons.cut} />
            </span>
            <span className="sheet-tool-btn">
              <SvgIcon svg={icons.copy} />
            </span>
            <span className="sheet-ribbon-group-label">Clipboard</span>
          </div>

          <div className="sheet-ribbon-group" data-group="Font">
            <span className="sheet-font-select" style={{ width: 98 }}>
              Calibri <SvgIcon svg={icons.chevronDown} />
            </span>
            <span className="sheet-font-select" style={{ width: 44 }}>
              11 <SvgIcon svg={icons.chevronDown} />
            </span>
            <span className="sheet-tool-btn">
              <SvgIcon svg={icons.bold} />
            </span>
            <span className="sheet-tool-btn">
              <SvgIcon svg={icons.italic} />
            </span>
            <span className="sheet-tool-btn">
              <SvgIcon svg={icons.underline} />
            </span>
            <span className="sheet-tool-btn">
              <span className="sheet-color-swatch">
                <span>A</span>
                <span
                  className="sheet-color-bar"
                  style={{ background: '#c4314b' }}
                />
              </span>
            </span>
            <span className="sheet-ribbon-group-label">Font</span>
          </div>

          <div className="sheet-ribbon-group" data-group="Alignment">
            <span className="sheet-tool-btn">
              <SvgIcon svg={icons.alignLeft} />
            </span>
            <span className="sheet-tool-btn">
              <SvgIcon svg={icons.alignCenter} />
            </span>
            <span className="sheet-tool-btn">
              <SvgIcon svg={icons.alignRight} />
            </span>
            <span className="sheet-ribbon-group-label">Alignment</span>
          </div>

          <div className="sheet-ribbon-group" data-group="Number">
            <span className="sheet-font-select" style={{ width: 88 }}>
              General <SvgIcon svg={icons.chevronDown} />
            </span>
            <span className="sheet-num-pill">$</span>
            <span className="sheet-num-pill">%</span>
            <span className="sheet-num-pill">,</span>
            <span className="sheet-tool-btn">
              <SvgIcon svg={icons.number} />
            </span>
            <span className="sheet-ribbon-group-label">Number</span>
          </div>
        </div>
      </div>

      <div className="sheet-formula-bar">
        <div className="sheet-name-box" aria-label="Name box">
          <span>{nameBox}</span>
          <SvgIcon svg={icons.chevronDown} />
        </div>
        <div className="sheet-formula-actions" aria-hidden="true">
          <span className="sheet-fx-label">fx</span>
        </div>
        <textarea
          ref={formulaInputRef}
          className="sheet-formula-input"
          aria-label="Formula bar"
          placeholder={formulaPlaceholder}
          value={formula}
          readOnly={formulaReadOnly}
          rows={lineCount}
          onChange={(e) => onFormulaChange(e.target.value)}
          onKeyDown={handleFormulaKeyDown}
          onBlur={onFormulaBlur}
        />
      </div>

      <div className="sheet-grid-host">{children}</div>

      <div className="sheet-tab-strip">
        <button
          type="button"
          className="sheet-tab-nav"
          aria-label="Previous sheets"
          disabled={!canTabPrev}
          onClick={onTabPrev}
        >
          <SvgIcon svg={icons.chevronLeft} />
        </button>
        <button
          type="button"
          className="sheet-tab-nav"
          aria-label="Next sheets"
          disabled={!canTabNext}
          onClick={onTabNext}
        >
          <SvgIcon svg={icons.chevronRight} />
        </button>
        {tabs.map((tab) => (
          <button
            key={tab.id}
            type="button"
            title={tab.label}
            aria-label={tab.label}
            className={`sheet-tab${tab.id === activeTab ? ' active' : ''}${
              tab.bold ? ' bold' : ''
            }`}
            onClick={() => onTab(tab.id)}
            onContextMenu={(e) => {
              if (onTabContextMenu) {
                e.preventDefault();
                onTabContextMenu(tab, e);
              }
            }}
          >
            {tab.label}
          </button>
        ))}
        {hasMoreTabs && (
          <button
            type="button"
            className="sheet-tab-nav"
            aria-label="More sheets"
            title="All sheets"
            onClick={onMoreTabs}
          >
            <SvgIcon svg={icons.chevronDown} />
          </button>
        )}
        <button
          type="button"
          className="sheet-tab-nav"
          aria-label="All sheets"
          title="All sheets"
          onClick={onMoreTabs}
        >
          <SvgIcon svg={icons.add} />
        </button>
      </div>

      <footer className="sheet-status-bar">
        <div className="sheet-status-left">
          <button
            type="button"
            className="sheet-status-btn"
            aria-label={`Status: ${status}`}
            onClick={onStatusClick}
          >
            {status}
          </button>
          {statusText && (
            <span className="sheet-status-text" title={statusText}>
              {statusText}
            </span>
          )}
          {statusNotice && (
            <span className="sheet-status-notice" title={statusNotice}>
              {statusNotice}
            </span>
          )}
          {statusActionLabel && onStatusAction && (
            <button
              type="button"
              className="sheet-status-action"
              disabled={statusActionDisabled}
              onClick={onStatusAction}
            >
              {statusActionLabel}
            </button>
          )}
          {statusDismissLabel && onStatusDismiss && (
            <button
              type="button"
              className="sheet-status-action subtle"
              onClick={onStatusDismiss}
            >
              {statusDismissLabel}
            </button>
          )}
        </div>
        <div className="sheet-status-right">
          {statusRight && <span>{statusRight}</span>}
          <div className="sheet-zoom" aria-hidden="true">
            <span>−</span>
            <span className="sheet-zoom-track" />
            <span>+</span>
            <span>100%</span>
          </div>
        </div>
      </footer>
    </div>
  );
}

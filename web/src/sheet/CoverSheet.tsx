import { useMemo, useState, type KeyboardEvent } from 'react';
import { SheetShell, type SheetTabItem } from './SheetShell';

const COVER_COLS = ['A', 'B', 'C', 'D', 'E', 'F', 'G', 'H'];
const MIN_COVER_ROWS = 30;

const COVER_TABS: SheetTabItem[] = [
  { id: 'Budget', label: 'Budget', bold: false },
  { id: 'Q1', label: 'Q1', bold: false },
  { id: 'Q2', label: 'Q2', bold: false },
  { id: 'Summary', label: 'Summary', bold: false },
];

interface CoverCell {
  display: string;
  formula?: string;
  align?: 'left' | 'right';
  bold?: boolean;
}

interface CoverSheetData {
  rows: CoverCell[][];
  defaultRow: number;
  defaultCol: number;
  sumLabel: string;
}

const SHEETS: Record<string, CoverSheetData> = {
  Budget: {
    defaultRow: 12,
    defaultCol: 5,
    sumLabel: 'Sum: 182,638',
    rows: [
      [
        { display: 'Category', bold: true },
        { display: 'Q1 Plan', align: 'right', bold: true },
        { display: 'Q2 Plan', align: 'right', bold: true },
        { display: 'Q3 Plan', align: 'right', bold: true },
        { display: 'Q4 Plan', align: 'right', bold: true },
        { display: 'FY Total', align: 'right', bold: true },
      ],
      [
        { display: 'Cloud Infrastructure' },
        { display: '14,200', align: 'right' },
        { display: '14,800', align: 'right' },
        { display: '15,100', align: 'right' },
        { display: '15,400', align: 'right' },
        { display: '59,500', formula: '=SUM(B2:E2)', align: 'right' },
      ],
      [
        { display: 'Software Licenses' },
        { display: '4,600', align: 'right' },
        { display: '4,600', align: 'right' },
        { display: '4,900', align: 'right' },
        { display: '4,900', align: 'right' },
        { display: '19,000', formula: '=SUM(B3:E3)', align: 'right' },
      ],
      [
        { display: 'Hardware Refresh' },
        { display: '8,500', align: 'right' },
        { display: '2,200', align: 'right' },
        { display: '3,000', align: 'right' },
        { display: '6,800', align: 'right' },
        { display: '20,500', formula: '=SUM(B4:E4)', align: 'right' },
      ],
      [
        { display: 'Travel & Offsites' },
        { display: '3,100', align: 'right' },
        { display: '5,400', align: 'right' },
        { display: '2,800', align: 'right' },
        { display: '4,200', align: 'right' },
        { display: '15,500', formula: '=SUM(B5:E5)', align: 'right' },
      ],
      [
        { display: 'Training & Books' },
        { display: '1,200', align: 'right' },
        { display: '1,200', align: 'right' },
        { display: '1,500', align: 'right' },
        { display: '1,500', align: 'right' },
        { display: '5,400', formula: '=SUM(B6:E6)', align: 'right' },
      ],
      [
        { display: 'Security Audits' },
        { display: '0', align: 'right' },
        { display: '6,500', align: 'right' },
        { display: '0', align: 'right' },
        { display: '6,500', align: 'right' },
        { display: '13,000', formula: '=SUM(B7:E7)', align: 'right' },
      ],
      [
        { display: 'Contractors' },
        { display: '9,000', align: 'right' },
        { display: '9,000', align: 'right' },
        { display: '7,500', align: 'right' },
        { display: '7,500', align: 'right' },
        { display: '33,000', formula: '=SUM(B8:E8)', align: 'right' },
      ],
      [
        { display: 'Office Supplies' },
        { display: '850', align: 'right' },
        { display: '780', align: 'right' },
        { display: '920', align: 'right' },
        { display: '890', align: 'right' },
        { display: '3,440', formula: '=SUM(B9:E9)', align: 'right' },
      ],
      [
        { display: 'Telecom & ISP' },
        { display: '1,150', align: 'right' },
        { display: '1,150', align: 'right' },
        { display: '1,150', align: 'right' },
        { display: '1,150', align: 'right' },
        { display: '4,600', formula: '=SUM(B10:E10)', align: 'right' },
      ],
      [
        { display: 'Contingency (5%)' },
        { display: '2,130', align: 'right' },
        { display: '2,282', align: 'right' },
        { display: '1,844', align: 'right' },
        { display: '2,442', align: 'right' },
        { display: '8,698', formula: '=SUM(B11:E11)', align: 'right' },
      ],
      [
        { display: 'Total', bold: true },
        { display: '44,730', formula: '=SUM(B2:B11)', align: 'right', bold: true },
        { display: '47,912', formula: '=SUM(C2:C11)', align: 'right', bold: true },
        { display: '38,714', formula: '=SUM(D2:D11)', align: 'right', bold: true },
        { display: '51,282', formula: '=SUM(E2:E11)', align: 'right', bold: true },
        { display: '182,638', formula: '=SUM(F2:F11)', align: 'right', bold: true },
      ],
    ],
  },
  Q1: {
    defaultRow: 9,
    defaultCol: 4,
    sumLabel: 'Sum: 43,890',
    rows: [
      [
        { display: 'Line Item', bold: true },
        { display: 'Jan', align: 'right', bold: true },
        { display: 'Feb', align: 'right', bold: true },
        { display: 'Mar', align: 'right', bold: true },
        { display: 'Q1 Actual', align: 'right', bold: true },
        { display: 'Variance', align: 'right', bold: true },
      ],
      [
        { display: 'Cloud Infrastructure' },
        { display: '4,680', align: 'right' },
        { display: '4,710', align: 'right' },
        { display: '4,790', align: 'right' },
        { display: '14,180', formula: '=SUM(B2:D2)', align: 'right' },
        { display: '-20', formula: '=E2-Budget!B2', align: 'right' },
      ],
      [
        { display: 'Software Licenses' },
        { display: '1,533', align: 'right' },
        { display: '1,533', align: 'right' },
        { display: '1,534', align: 'right' },
        { display: '4,600', formula: '=SUM(B3:D3)', align: 'right' },
        { display: '0', formula: '=E3-Budget!B3', align: 'right' },
      ],
      [
        { display: 'Hardware Refresh' },
        { display: '5,200', align: 'right' },
        { display: '1,900', align: 'right' },
        { display: '1,100', align: 'right' },
        { display: '8,200', formula: '=SUM(B4:D4)', align: 'right' },
        { display: '-300', formula: '=E4-Budget!B4', align: 'right' },
      ],
      [
        { display: 'Travel & Offsites' },
        { display: '940', align: 'right' },
        { display: '1,120', align: 'right' },
        { display: '880', align: 'right' },
        { display: '2,940', formula: '=SUM(B5:D5)', align: 'right' },
        { display: '-160', formula: '=E5-Budget!B5', align: 'right' },
      ],
      [
        { display: 'Training & Books' },
        { display: '380', align: 'right' },
        { display: '410', align: 'right' },
        { display: '360', align: 'right' },
        { display: '1,150', formula: '=SUM(B6:D6)', align: 'right' },
        { display: '-50', formula: '=E6-Budget!B6', align: 'right' },
      ],
      [
        { display: 'Contractors' },
        { display: '3,000', align: 'right' },
        { display: '3,000', align: 'right' },
        { display: '2,850', align: 'right' },
        { display: '8,850', formula: '=SUM(B7:D7)', align: 'right' },
        { display: '-150', formula: '=E7-Budget!B8', align: 'right' },
      ],
      [
        { display: 'Ops & Telecom' },
        { display: '1,310', align: 'right' },
        { display: '1,320', align: 'right' },
        { display: '1,340', align: 'right' },
        { display: '3,970', formula: '=SUM(B8:D8)', align: 'right' },
        { display: '-160', formula: '=E8-4130', align: 'right' },
      ],
      [
        { display: 'Q1 Total', bold: true },
        { display: '17,043', formula: '=SUM(B2:B8)', align: 'right', bold: true },
        { display: '13,993', formula: '=SUM(C2:C8)', align: 'right', bold: true },
        { display: '12,854', formula: '=SUM(D2:D8)', align: 'right', bold: true },
        { display: '43,890', formula: '=SUM(E2:E8)', align: 'right', bold: true },
        { display: '-840', formula: '=SUM(F2:F8)', align: 'right', bold: true },
      ],
    ],
  },
  Q2: {
    defaultRow: 9,
    defaultCol: 4,
    sumLabel: 'Sum: 47,912',
    rows: [
      [
        { display: 'Line Item', bold: true },
        { display: 'Apr', align: 'right', bold: true },
        { display: 'May', align: 'right', bold: true },
        { display: 'Jun', align: 'right', bold: true },
        { display: 'Q2 Forecast', align: 'right', bold: true },
        { display: '% of FY', align: 'right', bold: true },
      ],
      [
        { display: 'Cloud Infrastructure' },
        { display: '4,900', align: 'right' },
        { display: '4,950', align: 'right' },
        { display: '4,950', align: 'right' },
        { display: '14,800', formula: '=SUM(B2:D2)', align: 'right' },
        { display: '24.9%', formula: '=E2/Budget!F2', align: 'right' },
      ],
      [
        { display: 'Software Licenses' },
        { display: '1,533', align: 'right' },
        { display: '1,533', align: 'right' },
        { display: '1,534', align: 'right' },
        { display: '4,600', formula: '=SUM(B3:D3)', align: 'right' },
        { display: '24.2%', formula: '=E3/Budget!F3', align: 'right' },
      ],
      [
        { display: 'Hardware Refresh' },
        { display: '1,200', align: 'right' },
        { display: '500', align: 'right' },
        { display: '500', align: 'right' },
        { display: '2,200', formula: '=SUM(B4:D4)', align: 'right' },
        { display: '10.7%', formula: '=E4/Budget!F4', align: 'right' },
      ],
      [
        { display: 'Travel & Offsites' },
        { display: '1,200', align: 'right' },
        { display: '3,000', align: 'right' },
        { display: '1,200', align: 'right' },
        { display: '5,400', formula: '=SUM(B5:D5)', align: 'right' },
        { display: '34.8%', formula: '=E5/Budget!F5', align: 'right' },
      ],
      [
        { display: 'Security Audits' },
        { display: '0', align: 'right' },
        { display: '3,250', align: 'right' },
        { display: '3,250', align: 'right' },
        { display: '6,500', formula: '=SUM(B6:D6)', align: 'right' },
        { display: '50.0%', formula: '=E6/Budget!F7', align: 'right' },
      ],
      [
        { display: 'Contractors' },
        { display: '3,000', align: 'right' },
        { display: '3,000', align: 'right' },
        { display: '3,000', align: 'right' },
        { display: '9,000', formula: '=SUM(B7:D7)', align: 'right' },
        { display: '27.3%', formula: '=E7/Budget!F8', align: 'right' },
      ],
      [
        { display: 'Other & Contingency' },
        { display: '1,790', align: 'right' },
        { display: '1,810', align: 'right' },
        { display: '1,812', align: 'right' },
        { display: '5,412', formula: '=SUM(B8:D8)', align: 'right' },
        { display: '24.4%', formula: '=E8/22138', align: 'right' },
      ],
      [
        { display: 'Q2 Total', bold: true },
        { display: '13,623', formula: '=SUM(B2:B8)', align: 'right', bold: true },
        { display: '18,043', formula: '=SUM(C2:C8)', align: 'right', bold: true },
        { display: '16,246', formula: '=SUM(D2:D8)', align: 'right', bold: true },
        { display: '47,912', formula: '=SUM(E2:E8)', align: 'right', bold: true },
        { display: '26.2%', formula: '=E9/Budget!F12', align: 'right', bold: true },
      ],
    ],
  },
  Summary: {
    defaultRow: 6,
    defaultCol: 4,
    sumLabel: 'Average: 45,660',
    rows: [
      [
        { display: 'Department', bold: true },
        { display: 'Headcount', align: 'right', bold: true },
        { display: 'H1 Budget', align: 'right', bold: true },
        { display: 'H2 Budget', align: 'right', bold: true },
        { display: 'FY Total', align: 'right', bold: true },
        { display: 'Status', align: 'left', bold: true },
      ],
      [
        { display: 'Platform Engineering' },
        { display: '14', align: 'right' },
        { display: '42,800', align: 'right' },
        { display: '41,200', align: 'right' },
        { display: '84,000', formula: '=SUM(C2:D2)', align: 'right' },
        { display: 'Approved' },
      ],
      [
        { display: 'Core Infrastructure' },
        { display: '8', align: 'right' },
        { display: '28,600', align: 'right' },
        { display: '30,900', align: 'right' },
        { display: '59,500', formula: '=SUM(C3:D3)', align: 'right' },
        { display: 'Approved' },
      ],
      [
        { display: 'Security & Compliance' },
        { display: '4', align: 'right' },
        { display: '11,400', align: 'right' },
        { display: '10,600', align: 'right' },
        { display: '22,000', formula: '=SUM(C4:D4)', align: 'right' },
        { display: 'In Review' },
      ],
      [
        { display: 'Operations & G&A' },
        { display: '6', align: 'right' },
        { display: '9,842', align: 'right' },
        { display: '7,296', align: 'right' },
        { display: '17,138', formula: '=SUM(C5:D5)', align: 'right' },
        { display: 'Approved' },
      ],
      [
        { display: 'Total', bold: true },
        { display: '32', formula: '=SUM(B2:B5)', align: 'right', bold: true },
        { display: '92,642', formula: '=SUM(C2:C5)', align: 'right', bold: true },
        { display: '89,996', formula: '=SUM(D2:D5)', align: 'right', bold: true },
        { display: '182,638', formula: '=SUM(E2:E5)', align: 'right', bold: true },
        { display: 'On Track', bold: true },
      ],
    ],
  },
};

interface CoverSheetProps {
  title: string;
  status: string;
  onStatusClick?: () => void;
  onSettingsClick?: () => void;
}

export function CoverSheet({
  title,
  status,
  onStatusClick,
  onSettingsClick,
}: CoverSheetProps) {
  const [activeTab, setActiveTab] = useState('Budget');
  const [searchQuery, setSearchQuery] = useState('');
  const sheet = SHEETS[activeTab] ?? SHEETS.Budget;
  const [selRow, setSelRow] = useState(sheet.defaultRow);
  const [selCol, setSelCol] = useState(sheet.defaultCol);

  const handleSelectTab = (tabId: string) => {
    setActiveTab(tabId);
    const next = SHEETS[tabId] ?? SHEETS.Budget;
    setSelRow(next.defaultRow);
    setSelCol(next.defaultCol);
  };

  const selectedCell = useMemo(() => {
    const r = sheet.rows[selRow - 1];
    return r?.[selCol];
  }, [sheet, selRow, selCol]);

  const nameBox = `${COVER_COLS[selCol] ?? 'A'}${selRow}`;
  const formula = selectedCell?.formula ?? selectedCell?.display ?? '';

  const totalRows = Math.max(MIN_COVER_ROWS, sheet.rows.length + 4);
  const queryLower = searchQuery.trim().toLowerCase();

  const handleKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === 'ArrowUp') {
      e.preventDefault();
      setSelRow((r) => Math.max(1, r - 1));
    } else if (e.key === 'ArrowDown') {
      e.preventDefault();
      setSelRow((r) => Math.min(totalRows, r + 1));
    } else if (e.key === 'ArrowLeft') {
      e.preventDefault();
      setSelCol((c) => Math.max(0, c - 1));
    } else if (e.key === 'ArrowRight') {
      e.preventDefault();
      setSelCol((c) => Math.min(COVER_COLS.length - 1, c + 1));
    }
  };

  return (
    <SheetShell
      title={title}
      nameBox={nameBox}
      formula={formula}
      formulaReadOnly
      onFormulaChange={() => {}}
      onFormulaEnter={() => {}}
      searchValue={searchQuery}
      onSearchChange={setSearchQuery}
      tabs={COVER_TABS}
      activeTab={activeTab}
      onTab={handleSelectTab}
      status={status}
      statusRight={sheet.sumLabel}
      onStatusClick={onStatusClick}
      onSettingsClick={onSettingsClick}
    >
      <div tabIndex={0} className="sheet-grid-scroll" onKeyDown={handleKeyDown}>
        <table className="sheet-table">
          <colgroup>
            <col style={{ width: 40 }} />
            <col style={{ width: 220 }} />
            <col style={{ width: 118 }} />
            <col style={{ width: 118 }} />
            <col style={{ width: 118 }} />
            <col style={{ width: 118 }} />
            <col style={{ width: 126 }} />
            <col style={{ width: 110 }} />
            <col />
          </colgroup>
          <thead>
            <tr>
              <th className="sheet-corner-hdr" />
              {COVER_COLS.map((c, idx) => (
                <th
                  key={c}
                  className={`sheet-col-hdr${selCol === idx ? ' selected' : ''}`}
                >
                  {c}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {Array.from({ length: totalRows }).map((_, rIdx) => {
              const rowNum = rIdx + 1;
              const row = sheet.rows[rIdx];
              const isTotalRow = rIdx === sheet.rows.length - 1;
              return (
                <tr key={rowNum}>
                  <td
                    className={`sheet-row-hdr${
                      selRow === rowNum ? ' selected' : ''
                    }`}
                  >
                    {rowNum}
                  </td>
                  {COVER_COLS.map((colKey, cIdx) => {
                    const cell = row?.[cIdx];
                    const isSel = selRow === rowNum && selCol === cIdx;
                    const isMatch =
                      Boolean(queryLower) &&
                      Boolean(cell?.display.toLowerCase().includes(queryLower));
                    const isDataCol = cIdx < 6;
                    return (
                      <td
                        key={colKey}
                        className={`sheet-cell${
                          rIdx === 0 && isDataCol ? ' header-row' : ''
                        }${isTotalRow && isDataCol ? ' total-row' : ''}${
                          isSel ? ' selected' : ''
                        }${isMatch ? ' flash' : ''}`}
                        style={{
                          textAlign: cell?.align ?? 'left',
                          fontWeight: cell?.bold ? 600 : 400,
                        }}
                        onClick={() => {
                          setSelRow(rowNum);
                          setSelCol(cIdx);
                        }}
                      >
                        {cell?.display ?? ''}
                      </td>
                    );
                  })}
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </SheetShell>
  );
}

import test from 'node:test';
import assert from 'node:assert/strict';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { useDataTable } from '../../frontend/ui/useDataTable.js';

test('a table opens on the page of the row that starts expanded, and on its first without one', () => {
  const rows = Array.from({ length: 45 }, (_, index) => ({ id: String(index) }));
  const shown = (expanded?: string[]) => {
    const Rows = () => {
      const table = useDataTable({
        columns: [{ id: 'id', header: 'ID', cell: (row) => row.id }],
        rows,
        rowId: (row) => row.id,
        pageSize: 20,
        expanded,
      });
      return table.rows.map((row) => (row.context.expanded ? `[${row.id}]` : row.id)).join();
    };
    return renderToStaticMarkup(createElement(Rows)).split(',');
  };
  assert.deepEqual([shown().length, shown()[0]], [20, '0']);
  assert.deepEqual([shown(['gone']).length, shown(['gone'])[0]], [20, '0']);
  assert.deepEqual(shown(['41']), ['40', '[41]', '42', '43', '44']);
});

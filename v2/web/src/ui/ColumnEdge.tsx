/** The border at the right of a heading, to drag: see `useColumnWidths`. */
export function ColumnEdge({ of }: { of: string }) {
  return (
    <span
      data-edge
      role="separator"
      aria-orientation="vertical"
      aria-label={`Width of ${of}`}
      aria-valuenow={0}
      tabIndex={0}
      title="Drag to resize. Double-click for the usual widths."
      className="column-edge"
    />
  )
}

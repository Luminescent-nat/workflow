type SubprojectPickerProps = {
  labels: string[];
  selected: number;
  onSelect: (index: number) => void;
  onAdd: () => void;
  onRemove: () => void;
  addLabel: string;
  removeLabel: string;
  groupLabel: string;
};

export function SubprojectPicker({
  labels,
  selected,
  onSelect,
  onAdd,
  onRemove,
  addLabel,
  removeLabel,
  groupLabel,
}: SubprojectPickerProps) {
  const canAdd = labels.length < 4;
  const canRemove = labels.length > 1;

  return (
    <div className="space-y-3">
      <span className="block text-sm font-medium text-[var(--brand-700)]">
        {groupLabel}
      </span>
      <div
        role="group"
        aria-label={groupLabel}
        className="flex flex-wrap items-center gap-2"
      >
        {labels.map((label, index) => {
          const isSelected = selected === index;

          return (
            <button
              key={`${index}-${label}`}
              type="button"
              aria-pressed={isSelected}
              onClick={() => onSelect(index)}
              className={`rounded-full border px-4 py-2 text-sm font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--brand-500)] focus-visible:ring-offset-2 ${
                isSelected
                  ? "border-[var(--brand-600)] bg-[var(--brand-600)] text-white shadow-sm"
                  : "border-[var(--brand-200)] bg-white text-[var(--brand-700)] hover:border-[var(--brand-300)] hover:bg-[var(--brand-50)]"
              }`}
            >
              {label}
            </button>
          );
        })}

        <button
          type="button"
          onClick={onAdd}
          disabled={!canAdd}
          className="rounded-full border border-dashed border-[var(--brand-300)] bg-[var(--brand-50)] px-4 py-2 text-sm font-medium text-[var(--brand-700)] transition-colors hover:border-[var(--brand-500)] hover:bg-[var(--brand-100)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--brand-500)] focus-visible:ring-offset-2 disabled:cursor-not-allowed disabled:opacity-50"
        >
          {addLabel}
        </button>

        <button
          type="button"
          onClick={onRemove}
          disabled={!canRemove}
          className="rounded-full px-3 py-2 text-sm font-medium text-[var(--brand-600)] transition-colors hover:bg-[var(--brand-50)] hover:text-[var(--brand-700)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--brand-500)] focus-visible:ring-offset-2 disabled:cursor-not-allowed disabled:opacity-50"
        >
          {removeLabel}
        </button>
      </div>
    </div>
  );
}

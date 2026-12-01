// A pick list you can search: the ARIA 1.2 combobox pattern (an input with role=combobox, a listbox popup,
// aria-activedescendant). Typing filters by label and group (combobox-filter.ts) and marks the matches; arrows
// move, Enter picks, Esc closes. Closed, the input shows the picked option. `Picker` uses it only for lists longer
// than SEARCH_FROM and a plain <select> otherwise.
import { Fragment, useEffect, useId, useRef, useState } from "react";
import { filterOptions, highlight, moveActive, searchable, type Opt } from "./combobox-filter";

export type { Opt } from "./combobox-filter";

/** The props a Field hands its control, plus a name for controls without a visible label. */
interface ControlProps {
  id?: string;
  "aria-label"?: string;
  "aria-describedby"?: string;
  "aria-invalid"?: boolean;
  onBlur?: () => void;
}

interface PickerProps extends ControlProps {
  value: string;
  onChange: (v: string) => void;
  options: Opt[];
  disabled?: boolean;
  mono?: boolean;
  className?: string;
  /** Typed text that fits nothing can still be used: "Use 'text'" picks it (e.g. a model the list lacks). */
  custom?: (typed: string) => void;
  /** Shown when the value is none of the options. */
  placeholder?: string;
}

/** A plain select for a short list, a searchable combobox for a long one. */
export function Picker(props: PickerProps) {
  return searchable(props.options.length) ? <Combobox {...props} /> : <PlainSelect {...props} />;
}

function PlainSelect({ value, onChange, options, disabled, mono, className, placeholder, custom: _custom, ...aria }: PickerProps) {
  const sections = filterOptions(options, "");
  const known = options.some((o) => o.value === value);
  return (
    <select {...aria} className={`select${mono ? " input--mono" : ""}${className ? ` ${className}` : ""}`} value={value} disabled={disabled} onChange={(e) => onChange(e.target.value)}>
      {!known && <option value={value}>{value || placeholder || ""}</option>}
      {sections.map((s, i) =>
        s.group ? (
          <optgroup key={`${s.group}-${i}`} label={s.group}>
            {s.options.map((o) => (
              <option key={o.value} value={o.value}>
                {o.label}
              </option>
            ))}
          </optgroup>
        ) : (
          s.options.map((o) => (
            <option key={o.value} value={o.value}>
              {o.label}
            </option>
          ))
        ),
      )}
    </select>
  );
}

/** The text of the <label> that names the input, to name its listbox the same. */
const labelOf = (id: string) => document.querySelector(`label[for="${CSS.escape(id)}"]`)?.textContent?.trim() || "Options";

export function Combobox({ value, onChange, options, disabled, mono, className, custom, placeholder, id: idProp, onBlur, ...aria }: PickerProps) {
  const auto = useId();
  const id = idProp ?? auto;
  const listId = `${id}-list`;
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(-1);
  const list = useRef<HTMLUListElement>(null);

  const sections = filterOptions(options, query);
  const rows = sections.flatMap((s) => s.options);
  const typed = query.trim();
  const useTyped = !!custom && !!typed && rows.length === 0;
  const n = rows.length + (useTyped ? 1 : 0);
  const picked = options.find((o) => o.value === value);
  const shown = picked ? picked.label : value;

  const openList = () => {
    if (disabled || open) return;
    setOpen(true);
    setQuery("");
    setActive(Math.max(0, options.findIndex((o) => o.value === value)));
  };
  const close = () => {
    setOpen(false);
    setQuery("");
    setActive(-1);
  };
  const choose = (i: number) => {
    if (i < 0) return;
    if (i < rows.length) onChange(rows[i].value);
    else if (useTyped) custom!(typed);
    close();
  };

  // Keep the active row in view as the arrows move it.
  useEffect(() => {
    if (open && active >= 0) list.current?.querySelector(`#${CSS.escape(`${id}-opt-${active}`)}`)?.scrollIntoView({ block: "nearest" });
  }, [open, active, id]);

  const onKey = (e: React.KeyboardEvent<HTMLInputElement>) => {
    switch (e.key) {
      case "ArrowDown":
      case "ArrowUp":
        e.preventDefault();
        if (!open) return openList();
        if (e.altKey) return e.key === "ArrowUp" ? close() : undefined;
        setActive((i) => moveActive(i, e.key === "ArrowDown" ? 1 : -1, n));
        return;
      case "Home":
      case "End":
        if (!open) return;
        e.preventDefault();
        setActive(n ? (e.key === "Home" ? 0 : n - 1) : -1);
        return;
      case "Enter":
        // Never submits the form: Enter picks, or opens the list.
        e.preventDefault();
        if (open) choose(active);
        else openList();
        return;
      case "Escape":
        if (open) {
          e.preventDefault();
          e.stopPropagation();
          close();
        }
        return;
      case "Tab":
        if (open) close();
        return;
    }
  };

  let row = -1;
  return (
    <div className={`combo${className ? ` ${className}` : ""}`}>
      <input
        {...aria}
        id={id}
        type="text"
        role="combobox"
        aria-autocomplete="list"
        aria-expanded={open}
        aria-controls={listId}
        aria-activedescendant={open && active >= 0 && active < n ? `${id}-opt-${active}` : undefined}
        className={`input combo__input${mono ? " input--mono" : ""}`}
        value={open ? query : shown}
        placeholder={open ? shown || "Type to search" : placeholder}
        disabled={disabled}
        autoComplete="off"
        spellCheck={false}
        onClick={openList}
        onKeyDown={onKey}
        onChange={(e) => {
          if (!open) setOpen(true);
          setQuery(e.target.value);
          setActive(0);
        }}
        onBlur={() => {
          close();
          onBlur?.();
        }}
      />
      <span className="combo__chev" aria-hidden="true" />
      {open && (
        // Rows are picked on mousedown, before the input's blur closes the list.
        <ul ref={list} id={listId} role="listbox" aria-label={aria["aria-label"] ?? labelOf(id)} className={`combo__list${mono ? " mono" : ""}`} onMouseDown={(e) => e.preventDefault()}>
          {sections.map((s, si) => {
            const items = s.options.map((o) => {
              row++;
              const i = row;
              return (
                <li key={o.value} id={`${id}-opt-${i}`} role="option" aria-selected={i === active} data-picked={o.value === value || undefined} className="combo__opt" onMouseDown={() => choose(i)} onMouseMove={() => i !== active && setActive(i)}>
                  {highlight(o.label, query).map((p, k) => (p.hit ? <mark key={k}>{p.text}</mark> : <Fragment key={k}>{p.text}</Fragment>))}
                </li>
              );
            });
            if (!s.group) return <Fragment key={`s${si}`}>{items}</Fragment>;
            const head = `${id}-grp-${si}`;
            return (
              <li key={`s${si}`} role="presentation">
                <div id={head} className="combo__group" role="presentation">
                  {highlight(s.group, query).map((p, k) => (p.hit ? <mark key={k}>{p.text}</mark> : <Fragment key={k}>{p.text}</Fragment>))}
                </div>
                <ul role="group" aria-labelledby={head} className="combo__sub">
                  {items}
                </ul>
              </li>
            );
          })}
          {useTyped && (
            <li id={`${id}-opt-${rows.length}`} role="option" aria-selected={active === rows.length} className="combo__opt combo__opt--use" onMouseDown={() => choose(rows.length)} onMouseMove={() => setActive(rows.length)}>
              Use “{typed}”
            </li>
          )}
          {n === 0 && (
            <li role="presentation" className="combo__empty">
              No matches
            </li>
          )}
        </ul>
      )}
    </div>
  );
}

import type { SettingsValue } from '../../../../core/settings/api/index.js';
import type { FieldKind, FieldProps } from './kind.js';
import { checking, listed } from './options.js';

const chosen = (value: SettingsValue) => (Array.isArray(value) ? value : []);

/** Each option checked or not, kept in the order they are listed. */
function Checks({ field, id, value, before, change }: FieldProps<'many'>) {
  const picked = chosen(value);
  const shown = listed(field.options, [...chosen(before), ...picked]);
  return (
    <div className="settings-checks">
      {shown.map((option) => (
        <label key={option.value}>
          <input
            type="checkbox"
            name={id}
            checked={picked.includes(option.value)}
            onChange={(event) =>
              change(checking(shown, picked, option.value, event.target.checked))
            }
          />
          {option.label}
        </label>
      ))}
    </div>
  );
}

function Many(props: FieldProps<'many'>) {
  const { field, id } = props;
  return (
    <div className="settings-field settings-wide" role="group" aria-labelledby={`${id}-label`}>
      <span id={`${id}-label`}>{field.label}</span>
      <Checks {...props} />
    </div>
  );
}

/** Several of the options, in their order. */
export const many: FieldKind<'many'> = { Control: Many, labelled: () => true };

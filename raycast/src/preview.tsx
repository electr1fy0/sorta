import {
  Action,
  ActionPanel,
  Alert,
  Color,
  Icon,
  Keyboard,
  List,
  Toast,
  closeMainWindow,
  confirmAlert,
  showToast,
} from "@raycast/api";
import { showFailureToast, usePromise } from "@raycast/utils";
import { useState } from "react";
import { Change, Failed, Part, Preview, apply, undoing } from "./sorta";
import { Trouble } from "./trouble";
import {
  Names,
  asks,
  count,
  cut,
  cutPath,
  full,
  groups,
  headline,
  lands,
  name,
  outcome,
  picked,
  reading,
  spread,
} from "./words";

/** More lines than this make the list slow. The question before anything moves says how many aren't shown. */
const SHOWN = 500;

/** What was just done, with the message for it. */
export type Done = { title: string; message?: string; ids: string[]; back: boolean };

/** How the typed words were read. */
export function Understood({ parts, names }: { parts: Part[]; names: Names }) {
  return parts.length > 0 && <List.Item icon={Icon.Text} title="Understood" subtitle={reading(parts, names)} />;
}

/**
 * What would change: each file with the rule that takes it and where it goes. Only the first line changes files, and it
 * asks once more. Return on a file leaves it out.
 */
export function Files(props: {
  previews: Preview[];
  failed?: Failed[];
  parts?: Part[];
  names: Names;
  /** These changes put files back. */
  back?: boolean;
  ready: boolean;
  onDone: (done: Done) => void;
}) {
  const { previews, failed = [], parts = [], names, back = false, ready, onDone } = props;
  const [toggled, setToggled] = useState<ReadonlySet<string>>(new Set());
  const [busy, setBusy] = useState(false);
  const chosen = picked(previews, toggled);
  const total = previews.flatMap((preview) => preview.changes).length;
  const what = headline(previews, chosen, names, back);
  let room = SHOWN;

  const go = async () => {
    const hidden = total > SHOWN ? ` ${count(total - SHOWN)} of them are not shown in the list.` : "";
    const sure = await confirmAlert({
      title: `${what}?`,
      message: [
        ...spread(previews, chosen, names),
        back ? `They go back to where they were.${hidden}` : `You can undo this.${hidden}`,
      ].join("\n"),
      primaryAction: { title: what, style: Alert.ActionStyle.Default },
    });
    if (!sure) {
      return;
    }
    setBusy(true);
    const toast = await showToast({ style: Toast.Style.Animated, title: "Working" });
    try {
      const only = toggled.size ? chosen.map((change) => change.id) : undefined;
      const { folders, failed } = await apply(
        previews.map((preview) => preview.token),
        only,
      );
      await toast.hide();
      const { title, message } = outcome(folders, failed);
      const complete = folders.flatMap((folder) => folder.changes).length === chosen.length;
      // "Moved 3 files to Work", as the first line said it.
      const moved = complete && !back ? what.replace(/^Move /, "Moved ") : title;
      onDone({ title: moved, message, ids: folders.map((folder) => folder.id), back });
    } catch (error) {
      await showFailureToast(error, { title: "Nothing was changed" });
    }
    setBusy(false);
  };
  const toggle = (change: Change) => {
    const next = new Set(toggled);
    if (!next.delete(change.id)) {
      next.add(change.id);
    }
    setToggled(next);
  };

  return (
    <>
      <List.Section title="Nothing has moved yet">
        {total > 0 && (
          <List.Item
            id="go"
            icon={{ source: Icon.CheckCircle, tintColor: chosen.length ? Color.Green : Color.SecondaryText }}
            title={chosen.length ? what : "Every file is left out"}
            accessories={chosen.length ? [{ text: "Press Return" }] : []}
            actions={
              ready && !busy && chosen.length > 0 ? (
                <ActionPanel>
                  <Action title={`${what}…`} icon={Icon.CheckCircle} onAction={go} />
                </ActionPanel>
              ) : undefined
            }
          />
        )}
        <Understood parts={parts} names={names} />
      </List.Section>
      {previews.flatMap((preview) =>
        groups(preview, names).map(({ key, title, rule, changes }) => {
          const shown = changes.slice(0, room);
          room -= shown.length;
          const how = rule && `Rule ${rule.number}: ${asks(rule)}`;
          return (
            <List.Section key={key} title={title} subtitle={[count(changes.length), how].filter(Boolean).join(" · ")}>
              {shown.map((change) => (
                <File
                  key={change.id}
                  change={change}
                  root={preview.root}
                  rule={rule && rule.title}
                  names={names}
                  isIn={change.optional === toggled.has(change.id)}
                  onToggle={() => toggle(change)}
                />
              ))}
            </List.Section>
          );
        }),
      )}
      <List.Section title="These stay where they are">
        {failed.map(({ root, error }) => (
          <List.Item key={root} icon={Icon.ExclamationMark} title={name(root)} subtitle={error.message} />
        ))}
        {previews
          .flatMap(({ root, skipped }) => skipped.map(({ path, reason }) => ({ path: full(root, path), reason })))
          .slice(0, 20)
          .map(({ path, reason }) => (
            <List.Item key={path} icon={{ fileIcon: path }} title={cut(name(path), 40)} subtitle={reason} />
          ))}
      </List.Section>
    </>
  );
}

/** One file. Long names are cut, so that there is always room for where it goes. */
function File(props: {
  change: Change;
  root: string;
  rule?: string;
  names: Names;
  isIn: boolean;
  onToggle: () => void;
}) {
  const { change, root, rule, names, isIn, onToggle } = props;
  const path = full(root, change.from);
  const to = lands(change, root, names);
  const stays = change.optional ? "Extra copy, stays" : "Left out, stays";
  const by = rule && `by rule “${cut(rule, 20)}”`;
  const goes = `→ ${cutPath(to, 36)}`;
  // About 90 letters fit on a line.
  const room = Math.max(36, 90 - goes.length - (by?.length ?? 0));
  return (
    <List.Item
      id={change.id}
      icon={{ fileIcon: path }}
      title={{ value: cut(name(change.from), room), tooltip: path }}
      subtitle={by}
      quickLook={{ path }}
      accessories={
        isIn
          ? [{ text: { value: goes, color: Color.PrimaryText }, tooltip: full(root, change.to) }]
          : [{ tag: { value: stays, color: Color.Orange } }]
      }
      actions={
        <ActionPanel>
          <Action
            title={isIn ? "Leave This File out" : "Include This File"}
            icon={isIn ? Icon.MinusCircle : Icon.PlusCircle}
            onAction={onToggle}
          />
          <Action.ToggleQuickLook shortcut={Keyboard.Shortcut.Common.ToggleQuickLook} />
          <Action.ShowInFinder path={path} />
        </ActionPanel>
      }
    />
  );
}

/** What happened, once it did. Return closes it, so pressing it twice takes nothing back. */
export function Finished({ done, names, again }: { done: Done; names: Names; again: () => void }) {
  return (
    <List.Section title={done.back ? "The files are back" : "Done"}>
      <List.Item
        id="done"
        icon={{ source: Icon.CheckCircle, tintColor: Color.Green }}
        title={done.title}
        subtitle={done.message}
        actions={
          <ActionPanel>
            <Action title="Close" icon={Icon.CheckCircle} onAction={() => closeMainWindow({ clearRootSearch: true })} />
          </ActionPanel>
        }
      />
      {!done.back && done.ids.length > 0 && (
        <List.Item
          id="undo"
          icon={Icon.Undo}
          title="Undo"
          subtitle="See the files first, then put them back"
          actions={
            <ActionPanel>
              <Action.Push
                title="See What Goes Back"
                icon={Icon.Undo}
                target={<PutBack ids={done.ids} names={names} />}
                onPop={again}
              />
            </ActionPanel>
          }
        />
      )}
    </List.Section>
  );
}

/** What undoing these changes would do. */
export function PutBack({ ids, names }: { ids: string[]; names: Names }) {
  const [done, setDone] = useState<Done>();
  const { data, error, isLoading, revalidate } = usePromise(undoing, [ids], { onError: () => {} });
  return (
    <List isLoading={isLoading} navigationTitle="Undo" searchBarPlaceholder="Find a file">
      {done ? (
        <Finished done={done} names={names} again={() => {}} />
      ) : error ? (
        <Trouble error={error} again={revalidate} />
      ) : data?.some((preview) => preview.changes.length || preview.skipped.length) ? (
        <Files previews={data} names={names} back ready={!isLoading} onDone={setDone} />
      ) : (
        <List.EmptyView icon={Icon.Undo} title={isLoading ? "Looking at the files" : "Nothing can be put back"} />
      )}
    </List>
  );
}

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
import { FileDetail, Found, PastDetail, Summary, Words } from "./detail";
import { Change, Failed, Part, Preview, Rule, apply, undoing } from "./sorta";
import { Trouble } from "./trouble";
import { Names, count, cutPath, full, groups, headline, name, outcome, picked, plain, spread } from "./words";

/** More lines than this make the list slow. The question before anything moves says how many aren't shown. */
const SHOWN = 500;

/** What was just done, with the message for it. */
export type Done = { title: string; message?: string; ids: string[]; back: boolean };

/**
 * What would change: each file with the rule that takes it and where it goes. Only the first line changes files, and it
 * asks once more. Return on a file leaves it out.
 */
export function Files(props: {
  previews: Preview[];
  failed?: Failed[];
  parts?: Part[];
  names: Names;
  /** The line that is selected. Only that file is looked into. */
  selected?: string;
  /** These changes put files back. */
  back?: boolean;
  ready: boolean;
  onDone: (done: Done) => void;
}) {
  const { previews, failed = [], parts = [], names, selected, back = false, ready, onDone } = props;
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
            detail={
              <Summary
                title={chosen.length ? `${what}?` : "Every file is left out"}
                previews={previews}
                parts={parts}
                names={names}
                back={back}
              />
            }
            actions={
              ready && !busy && chosen.length > 0 ? (
                <ActionPanel>
                  <Action title={`${what}…`} icon={Icon.CheckCircle} onAction={go} />
                </ActionPanel>
              ) : undefined
            }
          />
        )}
      </List.Section>
      {previews.flatMap((preview) =>
        groups(preview, names).map(({ key, to, from, rule, changes }) => {
          const shown = changes.slice(0, room);
          room -= shown.length;
          return (
            <List.Section
              key={key}
              title={`→ ${cutPath(to, 28)}`}
              subtitle={rule ? `rule “${rule.title}”` : `from ${from}`}
            >
              {shown.map((change) => (
                <File
                  key={change.id}
                  change={change}
                  root={preview.root}
                  rule={rule}
                  parts={parts}
                  names={names}
                  isIn={change.optional === toggled.has(change.id)}
                  isOpen={selected === change.id}
                  onToggle={() => toggle(change)}
                />
              ))}
            </List.Section>
          );
        }),
      )}
      <List.Section title="These stay">
        {failed.map(({ root, error }) => (
          <List.Item
            key={root}
            icon={Icon.ExclamationMark}
            title={name(root)}
            detail={<Words markdown={`## ${plain(name(root))}\n\n${plain(error.message)}`} />}
          />
        ))}
        {previews
          .flatMap(({ root, skipped }) => skipped.map(({ path, reason }) => ({ path: full(root, path), reason })))
          .slice(0, 20)
          .map(({ path, reason }) => (
            <List.Item
              key={path}
              id={path}
              icon={{ fileIcon: path }}
              title={name(path)}
              detail={selected === path && <Found path={path} why={reason} names={names} />}
            />
          ))}
      </List.Section>
    </>
  );
}

/** One file. The mark says whether it goes along. */
function File(props: {
  change: Change;
  root: string;
  rule?: Rule;
  parts: Part[];
  names: Names;
  isIn: boolean;
  isOpen: boolean;
  onToggle: () => void;
}) {
  const { change, root, rule, parts, names, isIn, isOpen, onToggle } = props;
  const path = full(root, change.from);
  const stays = isIn ? undefined : change.optional ? "Stays, an extra copy" : "Stays, left out";
  return (
    <List.Item
      id={change.id}
      icon={{ fileIcon: path }}
      title={name(change.from)}
      quickLook={{ path }}
      accessories={[
        isIn
          ? { icon: { source: Icon.CheckCircle, tintColor: Color.Green }, tooltip: "Goes along" }
          : { icon: { source: Icon.Circle, tintColor: Color.SecondaryText }, tooltip: "Stays" },
      ]}
      detail={
        isOpen && <FileDetail change={change} root={root} rule={rule} parts={parts} names={names} stays={stays} />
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
        detail={<Words markdown={`## ${plain(done.title)}\n\n${plain(done.message ?? "")}`} />}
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
          detail={<PastDetail title={done.title} ids={done.ids} names={names} />}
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
  const [selected, setSelected] = useState<string>();
  const { data, error, isLoading, revalidate } = usePromise(undoing, [ids], { onError: () => {} });
  return (
    <List
      isLoading={isLoading}
      navigationTitle="Undo"
      searchBarPlaceholder="Find a file"
      isShowingDetail={!error}
      onSelectionChange={(id) => setSelected(id ?? undefined)}
    >
      {done ? (
        <Finished done={done} names={names} again={() => {}} />
      ) : error ? (
        <Trouble error={error} again={revalidate} />
      ) : data?.some((preview) => preview.changes.length || preview.skipped.length) ? (
        <Files previews={data} names={names} selected={selected} back ready={!isLoading} onDone={setDone} />
      ) : (
        <List.EmptyView icon={Icon.Undo} title={isLoading ? "Looking at the files" : "Nothing can be put back"} />
      )}
    </List>
  );
}

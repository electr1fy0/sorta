import { Action, ActionPanel, Color, Icon, Keyboard, List, Toast, showToast } from "@raycast/api";
import { showFailureToast } from "@raycast/utils";
import { homedir } from "node:os";
import { useState } from "react";
import { Change, Failed, Preview, apply, undo } from "./sorta";
import { count, full, goes, label, name, outcome, parent, picked, undoable, undoFolders } from "./words";

/** More lines than this make the list slow, and nobody reads them. */
const SHOWN = 300;

/** Makes the changes, and offers to take them back. */
async function go(previews: Preview[], toggled: ReadonlySet<string>, done: () => void) {
  const toast = await showToast({ style: Toast.Style.Animated, title: "Sorting" });
  try {
    const changes = picked(previews, toggled);
    const tokens = previews.map((preview) => preview.token);
    const { folders, failed } = await apply(tokens, toggled.size ? changes.map((change) => change.id) : undefined);
    const { title, message } = outcome(folders, failed);
    toast.style = Toast.Style.Success;
    toast.title = title;
    toast.message = message;
    const records = undoable(folders);
    if (records.length)
      toast.primaryAction = {
        title: "Undo",
        shortcut: { macOS: { modifiers: ["cmd"], key: "z" }, Windows: { modifiers: ["ctrl"], key: "z" } },
        onAction: async () => {
          try {
            const back = await undoFolders(records, undo);
            // No `done` here: it ran after sorting, and can pop the screen a second time.
            await showToast({
              style: back.failed ? Toast.Style.Failure : Toast.Style.Success,
              title: back.title,
              message: back.message,
            });
          } catch (error) {
            await showFailureToast(error, { title: "Couldn’t undo that" });
          }
        },
      };
    done();
  } catch (error) {
    await showFailureToast(error, { title: "Nothing was sorted" });
  }
}

/** The files that would change, by folder. Return changes them all, except those that were left out. */
export function Changes(props: {
  previews: Preview[];
  failed?: Failed[];
  note?: string;
  ready: boolean;
  done: () => void;
}) {
  const { previews, failed = [], note, ready, done } = props;
  const [toggled, setToggled] = useState<ReadonlySet<string>>(new Set());
  const [busy, setBusy] = useState(false);
  const chosen = picked(previews, toggled);
  let room = SHOWN;

  const run = async () => {
    setBusy(true);
    await go(previews, toggled, done);
    setBusy(false);
  };
  const toggle = (change: Change) => {
    const next = new Set(toggled);
    if (!next.delete(change.id)) {
      next.add(change.id);
    }
    setToggled(next);
  };
  const main = ready && !busy && chosen.length > 0 && (
    <Action title={label(chosen)} icon={Icon.Checkmark} onAction={run} />
  );

  return (
    <>
      {previews.map((preview) => {
        const shown = preview.changes.slice(0, room);
        room -= shown.length;
        const hidden = preview.changes.length - shown.length;
        const subtitle = [count(preview.changes.length), hidden && `${shown.length} shown`, note]
          .filter(Boolean)
          .join(" · ");
        return (
          <List.Section key={preview.token} title={name(preview.root)} subtitle={subtitle}>
            {shown.map((change) => {
              const isIn = change.optional === toggled.has(change.id);
              const path = full(preview.root, change.from);
              return (
                <List.Item
                  key={change.id}
                  id={change.id}
                  icon={{ fileIcon: path }}
                  title={name(change.from)}
                  subtitle={parent(change.from)}
                  quickLook={{ path }}
                  accessories={
                    isIn
                      ? [
                          {
                            icon: Icon.ArrowRight,
                            text: goes(change, homedir()),
                            tooltip: change.zip || (change.kind === "tag" ? goes(change, homedir()) : change.to),
                          },
                        ]
                      : [
                          {
                            tag: { value: change.optional ? "Extra copy, stays" : "Stays", color: Color.SecondaryText },
                          },
                        ]
                  }
                  actions={
                    <ActionPanel>
                      {main}
                      <Action
                        title={isIn ? "Leave This One out" : "Take This One in"}
                        icon={isIn ? Icon.MinusCircle : Icon.PlusCircle}
                        shortcut={{
                          macOS: { modifiers: ["cmd"], key: "l" },
                          Windows: { modifiers: ["ctrl"], key: "l" },
                        }}
                        onAction={() => toggle(change)}
                      />
                      <Action.ToggleQuickLook shortcut={Keyboard.Shortcut.Common.ToggleQuickLook} />
                      <Action.ShowInFinder path={path} />
                    </ActionPanel>
                  }
                />
              );
            })}
          </List.Section>
        );
      })}
      <Stayed previews={previews} failed={failed} main={main} />
    </>
  );
}

/** What fits and can't be changed, each with why. */
function Stayed({ previews, failed, main }: { previews: Preview[]; failed: Failed[]; main: React.ReactNode }) {
  const files = previews.flatMap((preview) => preview.skipped.map((skipped) => ({ root: preview.root, ...skipped })));
  const actions = main ? <ActionPanel>{main}</ActionPanel> : undefined;
  return (
    <List.Section title="Left Alone">
      {failed.map(({ root, error }) => (
        <List.Item
          key={root}
          icon={Icon.ExclamationMark}
          title={name(root)}
          subtitle={error.message}
          actions={actions}
        />
      ))}
      {files.slice(0, 50).map(({ root, path, reason }) => (
        <List.Item
          key={full(root, path)}
          icon={{ fileIcon: full(root, path) }}
          title={name(path)}
          subtitle={reason}
          actions={actions}
        />
      ))}
    </List.Section>
  );
}

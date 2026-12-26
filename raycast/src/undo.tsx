import { Action, ActionPanel, Icon, List, Toast, showToast } from "@raycast/api";
import { showFailureToast, usePromise } from "@raycast/utils";
import { homedir } from "node:os";
import { Past, sorta, undo } from "./sorta";
import { Trouble } from "./trouble";
import { count, name, short, together, undoFolders } from "./words";

export default function Command() {
  const { data, error, isLoading, revalidate } = usePromise(() => sorta<Past[]>(["history"]), [], {
    onError: () => {},
  });

  const takeBack = async (changes: Past[]) => {
    const toast = await showToast({ style: Toast.Style.Animated, title: "Putting files back" });
    try {
      const { title, message, failed } = await undoFolders(changes, undo);
      toast.style = failed ? Toast.Style.Failure : Toast.Style.Success;
      toast.title = title;
      toast.message = message;
    } catch (error) {
      await showFailureToast(error, { title: "Couldn’t undo that" });
    }
    revalidate();
  };

  return (
    <List isLoading={isLoading} searchBarPlaceholder="Search changes">
      {error ? (
        <Trouble error={error} again={revalidate} />
      ) : (
        <List.EmptyView icon={Icon.Clock} title="No changes yet" description="What Sorta moves shows up here." />
      )}
      {together(data ?? [])
        .slice(0, 200)
        .map((changes) => {
          const [first] = changes;
          const left = changes.filter((change) => change.can_undo);
          const files = changes.reduce((sum, change) => sum + change.count, 0);
          const several = `Changed ${count(files)} in ${changes.length} folders`;
          return (
            <List.Item
              key={first.id}
              icon={left.length ? Icon.Clock : Icon.Undo}
              title={changes.length > 1 ? several : first.summary}
              subtitle={
                changes.length > 1 ? changes.map((one) => name(one.root)).join(", ") : short(first.root, homedir())
              }
              accessories={[
                ...(changes.every((change) => change.undone_by) ? [{ tag: "Undone" }] : []),
                { date: new Date(first.created_at), tooltip: new Date(first.created_at).toLocaleString("en-US") },
              ]}
              actions={
                <ActionPanel>
                  {left.length > 0 && (
                    <Action title="Put Files Back" icon={Icon.Undo} onAction={() => takeBack(left)} />
                  )}
                  <Action.Open title="Open Folder" target={first.root} />
                </ActionPanel>
              }
            />
          );
        })}
    </List>
  );
}

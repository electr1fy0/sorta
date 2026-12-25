import { Action, ActionPanel, Color, Icon, List, Toast, showToast, useNavigation } from "@raycast/api";
import { showFailureToast, usePromise } from "@raycast/utils";
import { homedir } from "node:os";
import { Changes } from "./changes";
import { Preview, Watched, sorta } from "./sorta";
import { Trouble } from "./trouble";
import { name, parent, short } from "./words";

export default function Command() {
  const { data, error, isLoading, revalidate } = usePromise(() => sorta<Watched>(["watch"]), [], { onError: () => {} });

  const watch = async (path: string, on: boolean) => {
    const toast = await showToast({ style: Toast.Style.Animated, title: on ? "Starting to watch" : "Stopping" });
    try {
      await sorta([on ? "watch" : "unwatch", "--", path]);
      toast.style = Toast.Style.Success;
      toast.title = on ? `Watching ${name(path)}` : `No longer watching ${name(path)}`;
      toast.message = on ? "New files are sorted by its rules" : undefined;
      revalidate();
    } catch (error) {
      await showFailureToast(error, { title: `Couldn’t change ${name(path)}` });
    }
  };

  return (
    <List isLoading={isLoading} searchBarPlaceholder="Search folders">
      {error ? (
        <Trouble error={error} again={revalidate} />
      ) : (
        <List.EmptyView title="No folders yet" description="Open Sorta and add a folder, such as Downloads." />
      )}
      {data?.folders.map(({ path, watching }) => (
        <List.Item
          key={path}
          icon={{ fileIcon: path }}
          title={name(path)}
          subtitle={short(parent(path) ?? path, homedir())}
          accessories={
            data.paused
              ? [{ tag: { value: "Watching is paused", color: Color.SecondaryText } }]
              : watching
                ? [{ tag: { value: "Watching", color: Color.Green } }]
                : []
          }
          actions={
            <ActionPanel>
              <Action.Push title="Preview Sorting" icon={Icon.List} target={<Sort path={path} />} />
              {!data.paused && (
                <Action
                  title={watching ? "Stop Watching" : "Watch for New Files"}
                  icon={watching ? Icon.EyeDisabled : Icon.Eye}
                  onAction={() => watch(path, !watching)}
                />
              )}
              <Action.Open title="Open Folder" target={path} />
            </ActionPanel>
          }
        />
      ))}
    </List>
  );
}

/** What the folder's rules would do now. */
function Sort({ path }: { path: string }) {
  const { pop } = useNavigation();
  const { data, error, isLoading, revalidate } = usePromise(
    (path: string) => sorta<Preview>(["sort", "--", path]),
    [path],
    { onError: () => {} },
  );
  return (
    <List isLoading={isLoading} navigationTitle={`Sort ${name(path)}`} searchBarPlaceholder="Search files">
      {error ? (
        <Trouble error={error} again={revalidate} />
      ) : (
        <List.EmptyView
          icon={Icon.Checkmark}
          title="Nothing to sort"
          description="Every file is where its rules want it."
        />
      )}
      {data && data.changes.length > 0 && <Changes previews={[data]} ready={!isLoading} done={pop} />}
    </List>
  );
}

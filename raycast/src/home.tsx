import { Action, ActionPanel, Color, Icon, List, Toast, confirmAlert, showToast } from "@raycast/api";
import { showFailureToast, usePromise } from "@raycast/utils";
import { useState } from "react";
import { Done, Files, Finished, PutBack } from "./preview";
import { Past, Preview, Rule, Watched, sorta } from "./sorta";
import { Trouble } from "./trouble";
import { FolderDetail, PastDetail } from "./detail";
import { Names, allAsked, count, does, name, together } from "./words";

/** Turns watching on or off. Watching moves files later without a list, so it first says which rules do that. */
async function watch(path: string, on: boolean, names: Names): Promise<boolean> {
  try {
    if (on) {
      const { rules } = await sorta<{ rules: Rule[] }>(["rules", "--in", path]);
      const used = rules.filter((rule) => !rule.off && !rule.folders);
      if (!used.length) {
        await showToast({
          style: Toast.Style.Failure,
          title: `${name(path)} has no rules yet`,
          message: "Add one in Sorta",
        });
        return false;
      }
      const lines = used.slice(0, 8).map((rule) => `${allAsked(rule)} → ${does(rule, path, names)}`);
      const more = used.length > 8 ? [`and ${used.length - 8} more`] : [];
      const sure = await confirmAlert({
        title: `Sort new files in ${name(path)} automatically?`,
        message: ["From now on, files that arrive move without asking:", ...lines, ...more].join("\n"),
        primaryAction: { title: "Sort New Files" },
      });
      if (!sure) {
        return false;
      }
    }
    const toast = await showToast({ style: Toast.Style.Animated, title: on ? "Turning it on" : "Turning it off" });
    await sorta([on ? "watch" : "unwatch", "--", path]);
    toast.style = Toast.Style.Success;
    toast.title = on ? `New files in ${name(path)} are sorted from now on` : `New files in ${name(path)} stay`;
    return true;
  } catch (error) {
    await showFailureToast(error, { title: `Couldn’t change ${name(path)}` });
    return false;
  }
}

/** Before anything is typed: the folders, and what can be undone. Every line opens a list first. */
export function Home(props: { watched?: Watched; past: Past[]; names: Names; selected?: string; again: () => void }) {
  const { watched, past, names, selected, again } = props;
  const folders = watched?.folders ?? [];
  const undoable = together(past)
    .map((changes) => changes.filter((change) => change.can_undo))
    .filter((changes) => changes.length > 0);

  const isOn = (watching: boolean) => watching && !watched?.paused;

  return (
    <>
      <List.Section title="Or sort a folder by its rules">
        {folders.map(({ path, watching }) => (
          <List.Item
            key={path}
            id={path}
            icon={{ fileIcon: path }}
            title={name(path)}
            accessories={
              isOn(watching)
                ? [
                    {
                      icon: { source: Icon.Eye, tintColor: Color.Green },
                      tooltip: "New files are sorted automatically",
                    },
                  ]
                : []
            }
            detail={selected === path && <FolderDetail path={path} automatic={isOn(watching)} names={names} />}
            actions={
              <ActionPanel>
                <Action.Push
                  title="See What Would Move"
                  icon={Icon.List}
                  target={<Folder path={path} folders={folders.map((folder) => folder.path)} names={names} />}
                  onPop={again}
                />
                {!watched?.paused && (
                  <Action
                    title={watching ? "Stop Sorting New Files" : "Sort New Files Automatically…"}
                    icon={watching ? Icon.EyeDisabled : Icon.Eye}
                    onAction={async () => {
                      if (await watch(path, !watching, names)) {
                        again();
                      }
                    }}
                  />
                )}
                <Action.Open title="Open Folder" target={path} />
              </ActionPanel>
            }
          />
        ))}
      </List.Section>
      <List.Section title="Or undo">
        {undoable.slice(0, 3).map((changes) => {
          const files = changes.reduce((sum, change) => sum + change.count, 0);
          const [first] = changes;
          const title = changes.length > 1 ? `Changed ${count(files)}` : first.summary;
          const ids = changes.map((change) => change.id);
          return (
            <List.Item
              key={first.id}
              id={first.id}
              icon={Icon.Undo}
              title={title}
              accessories={[{ date: new Date(first.created_at) }]}
              detail={selected === first.id && <PastDetail title={title} ids={ids} names={names} />}
              actions={
                <ActionPanel>
                  <Action.Push
                    title="See What Goes Back"
                    icon={Icon.Undo}
                    target={<PutBack ids={ids} names={names} />}
                    onPop={again}
                  />
                </ActionPanel>
              }
            />
          );
        })}
      </List.Section>
    </>
  );
}

/** What the folder's rules would do now. */
function Folder(props: { path: string; folders: string[]; names: Names }) {
  const { folders, names } = props;
  const [path, setPath] = useState(props.path);
  const [selected, setSelected] = useState<string>();
  const [done, setDone] = useState<Done>();
  const { data, error, isLoading, revalidate } = usePromise(
    (path: string) => sorta<Preview>(["sort", "--", path]),
    [path],
    { onError: () => {} },
  );
  const again = () => {
    setDone(undefined);
    revalidate();
  };
  const choose = (folder: string) => {
    if (folder !== path) {
      setDone(undefined);
      setPath(folder);
    }
  };
  return (
    <List
      isLoading={isLoading}
      navigationTitle={`Sort ${name(path)}`}
      searchBarPlaceholder="Find a file"
      isShowingDetail={!error}
      onSelectionChange={(id) => setSelected(id ?? undefined)}
      searchBarAccessory={
        <List.Dropdown tooltip="Sort another folder" value={path} onChange={choose}>
          {folders.map((folder) => (
            <List.Dropdown.Item key={folder} title={name(folder)} value={folder} icon={{ fileIcon: folder }} />
          ))}
        </List.Dropdown>
      }
    >
      {done ? (
        <Finished done={done} names={names} again={again} />
      ) : error ? (
        <Trouble error={error} again={revalidate} />
      ) : data && !isLoading && (data.changes.length || data.skipped.length) ? (
        <Files
          key={data.token}
          previews={[data]}
          names={names}
          selected={selected}
          ready={!isLoading}
          onDone={setDone}
        />
      ) : (
        <List.EmptyView
          icon={{ source: Icon.CheckCircle, tintColor: Color.Green }}
          title={isLoading ? "Looking at the files" : "Nothing to sort"}
          description={isLoading ? undefined : `No rule of ${name(path)} moves a file. Rules are made in Sorta.`}
        />
      )}
    </List>
  );
}

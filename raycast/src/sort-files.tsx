import { Action, ActionPanel, Icon, Keyboard, List } from "@raycast/api";
import { usePromise } from "@raycast/utils";
import { useRef, useState } from "react";
import { Changes } from "./changes";
import { Said, sorta } from "./sorta";
import { Trouble } from "./trouble";
import { count, full, name, parent } from "./words";

const EXAMPLE = "PDFs in Downloads to Work";

export default function Command() {
  const [text, setText] = useState("");
  const abortable = useRef<AbortController>(null);
  const words = text.trim();
  const { data, error, isLoading, revalidate } = usePromise(
    async (words: string) => ({ words, said: await sorta<Said>(["say", "--", words], abortable.current?.signal) }),
    [words],
    // What went wrong is said in the list.
    { abortable, execute: words !== "", onError: () => {} },
  );
  // Until the answer for these words is there, Return does nothing.
  const ready = !isLoading && data?.words === words;

  return (
    <List
      searchText={text}
      onSearchTextChange={setText}
      searchBarPlaceholder={EXAMPLE}
      isLoading={words !== "" && isLoading}
      throttle
    >
      {words === "" ? (
        <List.EmptyView
          icon="icon.png"
          title="Say which files, and where they go"
          description={`Such as “${EXAMPLE}” or “screenshots older than a month to Trash”. You see the files before anything moves.`}
        />
      ) : error && !isLoading ? (
        <Trouble error={error} again={revalidate} />
      ) : (
        data && <Answer key={data.words} said={data.said} ready={ready} done={() => setText("")} />
      )}
    </List>
  );
}

function Answer({ said, ready, done }: { said: Said; ready: boolean; done: () => void }) {
  if (said.status === "unclear") {
    const why = said.why && said.why[0].toUpperCase() + said.why.slice(1);
    return <List.EmptyView icon={said.typing ? Icon.Pencil : Icon.QuestionMark} title={why || "Keep typing"} />;
  }
  if (said.status === "found") {
    const total = said.folders.flatMap((folder) => folder.files).length;
    if (!total && !said.failed.length) {
      return <List.EmptyView icon={Icon.MagnifyingGlass} title="No file fits" />;
    }
    return (
      <>
        {said.folders.map(({ root, files }) => (
          <List.Section
            key={root}
            title={name(root)}
            subtitle={`${count(files.length)} · add where they go, such as “to Work”`}
          >
            {files.slice(0, 100).map((file) => {
              const path = full(root, file.path);
              return (
                <List.Item
                  key={path}
                  icon={{ fileIcon: path }}
                  title={name(file.path)}
                  subtitle={parent(file.path)}
                  quickLook={{ path }}
                  actions={
                    <ActionPanel>
                      <Action.ToggleQuickLook shortcut={Keyboard.Shortcut.Common.ToggleQuickLook} />
                      <Action.Open title="Open File" target={path} />
                      <Action.ShowInFinder path={path} />
                    </ActionPanel>
                  }
                />
              );
            })}
          </List.Section>
        ))}
        {said.failed.map(({ root, error }) => (
          <List.Item key={root} icon={Icon.ExclamationMark} title={name(root)} subtitle={error.message} />
        ))}
      </>
    );
  }
  if (!said.folders.length && !said.failed.length) {
    return <List.EmptyView icon={Icon.MagnifyingGlass} title="No file fits" />;
  }
  const inNames = said.rule.name?.map((some) => `“${some[some.length - 1]}”`).join(" and ");
  const note = inNames && `with ${inNames} in the name`;
  return <Changes previews={said.folders} failed={said.failed} note={note} ready={ready} done={done} />;
}

import { Action, ActionPanel, Color, Icon, Keyboard, List } from "@raycast/api";
import { usePromise } from "@raycast/utils";
import { homedir } from "node:os";
import { useRef, useState } from "react";
import { Home } from "./home";
import { Done, Files, Finished, Understood } from "./preview";
import { Past, Said, Watched, sorta } from "./sorta";
import { Trouble } from "./trouble";
import { Names, count, cut, full, name, parent, place, short } from "./words";

const EXAMPLE = "PDFs in Downloads to Work";

export default function Command() {
  const [text, setText] = useState("");
  const [done, setDone] = useState<Done>();
  const abortable = useRef<AbortController>(null);
  const words = text.trim();
  const start = usePromise(
    async () => {
      const [watched, past] = await Promise.all([sorta<Watched>(["watch"]), sorta<Past[]>(["history"])]);
      return { watched, past };
    },
    [],
    { onError: () => {} },
  );
  const answer = usePromise(
    async (words: string) => ({ words, said: await sorta<Said>(["say", "--", words], abortable.current?.signal) }),
    [words],
    // What went wrong is said in the list.
    { abortable, execute: words !== "", onError: () => {} },
  );
  // Until the answer for these words is there, Return does nothing.
  const ready = !answer.isLoading && answer.data?.words === words;
  const again = () => {
    start.revalidate();
    if (words) {
      answer.revalidate();
    }
  };
  const type = (text: string) => {
    if (text) {
      setDone(undefined);
    }
    setText(text);
  };
  const finish = (done: Done) => {
    setDone(done);
    setText("");
    start.revalidate();
  };
  const startOver = () => {
    setDone(undefined);
    start.revalidate();
  };
  const names = { home: homedir(), folders: start.data?.watched.folders.map((folder) => folder.path) ?? [] };
  const error = words ? !answer.isLoading && answer.error : start.error;

  return (
    <List
      searchText={text}
      onSearchTextChange={type}
      searchBarPlaceholder={`Type what goes where: ${EXAMPLE}`}
      isLoading={words ? answer.isLoading : start.isLoading}
      throttle
    >
      {done ? (
        <Finished done={done} names={names} again={startOver} />
      ) : error ? (
        <Trouble error={error} again={again} />
      ) : words ? (
        answer.data && (
          <Answer
            key={answer.data.words}
            words={answer.data.words}
            said={answer.data.said}
            ready={ready}
            names={names}
            onType={setText}
            onDone={finish}
          />
        )
      ) : (
        <Home watched={start.data?.watched} past={start.data?.past ?? []} names={names} again={again} />
      )}
    </List>
  );
}

function Answer(props: {
  words: string;
  said: Said;
  ready: boolean;
  names: Names;
  onType: (text: string) => void;
  onDone: (done: Done) => void;
}) {
  const { words, said, ready, names, onType, onDone } = props;
  if (said.status === "unclear") {
    const [lost] = said.unknown;
    const why = lost ? `Sorta doesn’t understand “${lost}”` : said.why && said.why[0].toUpperCase() + said.why.slice(1);
    const title = said.typing || !why ? "Nothing moves yet. Keep typing" : `Nothing moves. ${why.replace(/\.$/, "")}.`;
    const icon = said.typing ? Icon.Pencil : { source: Icon.ExclamationMark, tintColor: Color.Orange };
    return (
      <List.Section title="Say which files, and where they go">
        <List.Item icon={icon} title={title} subtitle={`Such as “${EXAMPLE}”`} />
        <Understood parts={said.parts} names={names} />
      </List.Section>
    );
  }
  const nothing = (
    <List.Section title="Nothing moves">
      <List.Item icon={Icon.MagnifyingGlass} title="No file fits" />
      <Understood parts={said.parts} names={names} />
    </List.Section>
  );
  if (said.status === "found") {
    const files = said.folders.flatMap(({ root, files }) => files.map((file) => ({ ...file, root })));
    if (!files.length && !said.failed.length) {
      return nothing;
    }
    // They are already in this folder, so it is no choice.
    const places = names.folders.filter((folder) => said.folders.some(({ root }) => root !== folder));
    return (
      <>
        <List.Section title={`Found ${count(files.length)}. Say where they go, such as “to Work”`}>
          <Understood parts={said.parts} names={names} />
          {[...places, undefined].map((path) => (
            <List.Item
              key={path ?? "trash"}
              icon={path ? { fileIcon: path } : Icon.Trash}
              title={path ? `to ${name(path)}` : "to Trash"}
              subtitle={path && short(path, names.home)}
              actions={
                <ActionPanel>
                  <Action
                    title={path ? `Add “to ${name(path)}”` : "Add “to Trash”"}
                    icon={Icon.ArrowRight}
                    onAction={() => onType(`${words} to ${path ? place(path, names.folders, names.home) : "Trash"}`)}
                  />
                </ActionPanel>
              }
            />
          ))}
        </List.Section>
        <List.Section title="The files" subtitle={files.length > 100 ? "The first 100 shown" : undefined}>
          {files.slice(0, 100).map((file) => {
            const path = full(file.root, file.path);
            return (
              <List.Item
                key={path}
                icon={{ fileIcon: path }}
                title={cut(name(file.path), 50)}
                subtitle={[name(file.root), parent(file.path)].filter(Boolean).join("/")}
                quickLook={{ path }}
                actions={
                  <ActionPanel>
                    <Action.ToggleQuickLook shortcut={Keyboard.Shortcut.Common.ToggleQuickLook} />
                    <Action.ShowInFinder path={path} />
                  </ActionPanel>
                }
              />
            );
          })}
          {said.failed.map(({ root, error }) => (
            <List.Item key={root} icon={Icon.ExclamationMark} title={name(root)} subtitle={error.message} />
          ))}
        </List.Section>
      </>
    );
  }
  if (!said.folders.length && !said.failed.length) {
    return nothing;
  }
  return (
    <Files
      previews={said.folders}
      failed={said.failed}
      parts={said.parts}
      names={names}
      ready={ready}
      onDone={onDone}
    />
  );
}

import { Action, ActionPanel, Icon, List, Toast, openExtensionPreferences, showToast } from "@raycast/api";
import { showFailureToast } from "@raycast/utils";
import { SortaError, sorta } from "./sorta";

async function update(again: () => void) {
  const toast = await showToast({ style: Toast.Style.Animated, title: "Updating Sorta" });
  try {
    await sorta(["update"]);
    toast.style = Toast.Style.Success;
    toast.title = "Sorta is up to date";
    again();
  } catch (error) {
    await showFailureToast(error, { title: "Couldn’t update Sorta" });
  }
}

/** Why there is nothing to show, and what to do about it. */
export function Trouble({ error, again }: { error: Error; again: () => void }) {
  const code = error instanceof SortaError ? error.code : "";
  if (code === "not_installed") {
    return (
      <List.EmptyView
        icon={Icon.Download}
        title={error.message}
        description="Get the free app at trysorta.app, open it once, and come back."
        actions={
          <ActionPanel>
            <Action.OpenInBrowser title="Get Sorta" url="https://trysorta.app" />
            <Action title="Choose Where Sorta Is" icon={Icon.Gear} onAction={openExtensionPreferences} />
          </ActionPanel>
        }
      />
    );
  }
  const retry = <Action title="Try Again" icon={Icon.ArrowClockwise} onAction={again} />;
  if (code === "too_old") {
    return (
      <List.EmptyView
        icon={Icon.Download}
        title={error.message}
        description="Press Return to update it."
        actions={
          <ActionPanel>
            <Action title="Update Sorta" icon={Icon.Download} onAction={() => update(again)} />
            {retry}
          </ActionPanel>
        }
      />
    );
  }
  const description = code === "no_folders" ? "Open Sorta and add a folder, such as Downloads." : undefined;
  return (
    <List.EmptyView
      icon={Icon.ExclamationMark}
      title={error.message}
      description={description}
      actions={<ActionPanel>{retry}</ActionPanel>}
    />
  );
}

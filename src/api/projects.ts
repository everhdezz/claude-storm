import type { Project, ProjectSummary } from "../types";
import { call, callLocal, callOn, currentServerId } from "./tauri";
import { openRemoteProjectWindow } from "./remote";

export const PROJECTS_CHANGED = "projects-changed";

/** Lists all saved projects of this window's machine. */
export function listProjects(): Promise<ProjectSummary[]> {
  return call("list_projects");
}

/** Lists the projects of this machine (`server` null) or of a remote server. */
export function listProjectsOn(server: string | null): Promise<ProjectSummary[]> {
  return callOn(server, "list_projects");
}

/** Creates a project on this machine or on a remote server. */
export function createProjectOn(server: string | null, name: string): Promise<Project> {
  return callOn(server, "create_project", { name });
}

export function renameProjectOn(server: string | null, id: string, name: string): Promise<void> {
  return callOn(server, "rename_project", { id, name });
}

export function deleteProjectOn(server: string | null, id: string): Promise<void> {
  return callOn(server, "delete_project", { id });
}

/** Opens a project of this machine or of a remote server in its own window. */
export function openProjectWindowOn(server: string | null, id: string, name?: string): Promise<void> {
  return server ? openRemoteProjectWindow(server, id, name) : callLocal("open_project_window", { id });
}

/** Loads a full project with its repos. */
export function getProject(id: string): Promise<Project> {
  return call("get_project", { id });
}

/** Creates a new empty project. */
export function createProject(name: string): Promise<Project> {
  return call("create_project", { name });
}

/** Renames a project. */
export function renameProject(id: string, name: string): Promise<void> {
  return call("rename_project", { id, name });
}

/** Removes a project record without touching files on disk. */
export function deleteProject(id: string): Promise<void> {
  return call("delete_project", { id });
}

/** Opens (or focuses) the dedicated window of a project of this window's machine. */
export function openProjectWindow(id: string, name?: string): Promise<void> {
  return openProjectWindowOn(currentServerId(), id, name);
}

/** Brings the welcome window to the front. */
export function focusWelcomeWindow(): Promise<void> {
  return callLocal("focus_welcome_window");
}

/** Persists the layout and tool-window state of a project window. */
export function saveProjectUiState(id: string, state: unknown): Promise<void> {
  return call("save_project_ui_state", { id, state });
}

"use strict";

const token = location.hash.slice(1) || sessionStorage.getItem("dashboard-token");
if (location.hash) {
  sessionStorage.setItem("dashboard-token", token);
  history.replaceState(null, "", location.pathname);
}
const element = (id) => document.getElementById(id);
const pathLabel = (path) => path.path_bytes_hex
  ? `${path.path} [non-UTF-8 path bytes: ${path.path_bytes_hex}]`
  : path.path;
let state = null;
let batch = null;
let busy = false;

const api = async (path, body) => {
  const response = await fetch(path, {
    method: body === undefined ? "GET" : "POST",
    headers: { "X-Session-Token": token || "", "Content-Type": "application/json" },
    ...(body === undefined ? {} : { body: JSON.stringify(body) }),
  });
  const data = await response.json();
  if (response.status === 403) sessionStorage.removeItem("dashboard-token");
  if (!response.ok) throw new Error(data.error || `Command failed (${response.status}).`);
  return data;
};

const MAX_SELECTION = 200;
const chosen = new Set();

const selection = () => [...chosen];

const updateSelection = () => {
  const count = chosen.size;
  const bytes = state ? state.candidates.filter((candidate) => chosen.has(candidate.id))
    .reduce((sum, candidate) => sum + candidate.allocated_bytes, 0) : 0;
  element("selection-count").textContent = `${count} exact folder${count === 1 ? "" : "s"} selected`
    + `${count ? ` (${formatBytes(bytes)} on disk)` : ""}. Maximum ${MAX_SELECTION} per preview.`;
  element("preview").disabled = busy || count === 0 || count > MAX_SELECTION;
};

const formatBytes = (bytes) => {
  const units = ["B", "KiB", "MiB", "GiB", "TiB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return unit === 0 ? `${value} B` : `${value.toFixed(1)} ${units[unit]}`;
};

const clearPreview = () => {
  batch = null;
  element("preview-panel").hidden = true;
  element("trash-confirmation").value = "";
};

const showError = (error) => {
  element("error").textContent = error.message;
  element("error").hidden = false;
  element("status").textContent = "Command did not complete. Review the error before retrying.";
};

const command = async (message, action) => {
  if (busy) return;
  busy = true;
  element("error").hidden = true;
  element("status").textContent = message;
  document.querySelectorAll("button, select, #candidates input").forEach((control) => {
    control.disabled = true;
  });
  try {
    await action();
  } catch (error) {
    showError(error);
  } finally {
    busy = false;
    document.querySelectorAll("button, select").forEach((control) => {
      control.disabled = false;
    });
    element("candidates").querySelectorAll("input").forEach((control) => {
      control.disabled = control.dataset.disabled === "true";
    });
    updateSelection();
  }
};

const renderState = (next) => {
  state = next;
  clearPreview();
  element("root").textContent = pathLabel(state.root);
  element("cleanup-controls").hidden = !state.cleanup_enabled;
  element("report").innerHTML = state.report_html;
  element("report").querySelectorAll(":scope > header, :scope > aside.notice, :scope > footer").forEach((node) => {
    node.remove();
  });
  element("report-summary").replaceChildren();
  const reportCleanup = element("report").querySelector(":scope > section.cleanup");
  if (state.cleanup_enabled && reportCleanup) {
    // The interactive list replaces the report's read-only cleanup section in the same position.
    while (element("report").firstChild !== reportCleanup) {
      element("report-summary").append(element("report").firstChild);
    }
    reportCleanup.remove();
    const searchBlock = [...element("report-summary").children].find((node) => node.querySelector("#search"));
    if (searchBlock) element("report").prepend(searchBlock);
  }
  initializeReport();
  element("allowed-roots").replaceChildren();
  for (const root of state.allowed_roots) {
    const item = document.createElement("li");
    item.textContent = pathLabel(root);
    item.className = "path";
    element("allowed-roots").append(item);
  }
  if (state.allowed_roots.length === 0) {
    const item = document.createElement("li");
    item.textContent = "None. Approve a bounded parent root before selecting a folder.";
    element("allowed-roots").append(item);
  }
  renderOutcomes(state.outcomes);
  const eligible = new Set(state.candidates.filter((candidate) => !candidate.disabled_reason).map((candidate) => candidate.id));
  for (const id of chosen) {
    if (!eligible.has(id)) chosen.delete(id);
  }
  const kinds = new Map();
  for (const candidate of state.candidates) {
    const kind = kinds.get(candidate.kind) || { count: 0, bytes: 0 };
    kind.count += 1;
    kind.bytes += candidate.allocated_bytes;
    kinds.set(candidate.kind, kind);
  }
  const kindSelect = element("candidate-kind");
  const previousKind = kindSelect.value;
  kindSelect.replaceChildren(new Option(`All kinds (${state.candidates.length})`, ""));
  for (const [kind, totals] of [...kinds].sort((a, b) => b[1].bytes - a[1].bytes)) {
    kindSelect.append(new Option(`${kind} (${totals.count}, ${formatBytes(totals.bytes)})`, kind));
  }
  kindSelect.value = kinds.has(previousKind) ? previousKind : "";
  renderCandidates();
};

const shownCandidates = () => {
  const kind = element("candidate-kind").value;
  const order = element("candidate-sort").value;
  const shown = state.candidates.filter((candidate) => !kind || candidate.kind === kind);
  const bySize = (a, b) => b.allocated_bytes - a.allocated_bytes;
  return shown.sort(order === "path"
    ? (a, b) => pathLabel(a.path).localeCompare(pathLabel(b.path))
    : order === "kind" ? (a, b) => a.kind.localeCompare(b.kind) || bySize(a, b) : bySize);
};

const renderCandidates = () => {
  element("candidates").replaceChildren();
  if (!state) return;
  const shown = shownCandidates();
  for (const candidate of shown) {
    const row = document.createElement("div");
    row.className = "candidate";
    const input = document.createElement("input");
    input.type = "checkbox";
    input.id = `candidate-${candidate.id}`;
    input.value = candidate.id;
    input.checked = chosen.has(candidate.id);
    input.dataset.disabled = candidate.disabled_reason ? "true" : "false";
    input.disabled = busy || Boolean(candidate.disabled_reason);
    const label = document.createElement("label");
    label.htmlFor = input.id;
    const path = document.createElement("code");
    path.textContent = pathLabel(candidate.path);
    const detail = document.createElement("small");
    detail.textContent = `${candidate.allocated_size} on disk · ${candidate.kind}. ${candidate.disabled_reason || "Eligible for preview; contents will be checked again."}`;
    label.append(path, detail);
    if (candidate.guidance) {
      const guidance = document.createElement("small");
      guidance.className = "guidance";
      guidance.textContent = candidate.guidance;
      label.append(guidance);
    }
    row.append(input, label);
    if (candidate.suggested_root && !candidate.suggested_root.path_bytes_hex) {
      const exact = candidate.suggestion === "exact";
      const suggest = document.createElement("button");
      suggest.type = "button";
      suggest.className = "suggest-root";
      suggest.dataset.root = candidate.suggested_root.path;
      suggest.textContent = exact ? "Approve this folder…" : "Approve parent folder…";
      suggest.setAttribute("aria-label", `Approve ${exact ? "this exact folder" : "parent folder"} ${candidate.suggested_root.path} as a cleanup root`);
      row.append(suggest);
    }
    element("candidates").append(row);
  }
  const blocked = state.candidates.filter((candidate) => candidate.suggested_root).length;
  const eligible = state.candidates.filter((candidate) => !candidate.disabled_reason);
  element("candidate-summary").textContent = state.candidates.length === 0
    ? "No cleanup candidates in this scan."
    : `Showing ${shown.length} of ${state.candidates.length} cleanup folders. `
      + `${eligible.length} selectable (${formatBytes(eligible.reduce((sum, candidate) => sum + candidate.allocated_bytes, 0))}).`
      + (blocked ? ` ${blocked} need an approved root: use "Approve parent folder…" or "Approve this folder…", then type ALLOW.` : "");
  updateSelection();
};

const plural = (count, word, many = `${word}s`) => `${count.toLocaleString()} ${count === 1 ? word : many}`;

const renderProgress = (progress) => {
  const bar = element("scan-bar");
  if (progress.top_level_total > 0) {
    bar.max = progress.top_level_total;
    bar.value = progress.top_level_done;
  } else {
    bar.removeAttribute("value");
  }
  element("scan-bar-label").textContent = progress.top_level_total > 0
    ? `${progress.top_level_done} of ${plural(progress.top_level_total, "top-level item")} finished`
    : "Listing the scan root...";
  element("scan-summary").textContent = `${plural(progress.examined, "entry", "entries")} examined, `
    + `${plural(progress.files, "file")} found, ${progress.allocated_size} on disk so far `
    + `(${progress.elapsed_seconds}s).`;
  element("scan-found").replaceChildren(...progress.found.map((item) => {
    const row = document.createElement("li");
    row.className = item.status;
    const path = document.createElement("code");
    path.textContent = pathLabel(item.path);
    const detail = document.createElement("span");
    detail.className = "item-detail";
    detail.textContent = `${item.allocated_size} · ${plural(item.files, "file")}${item.status === "scanning" ? " · scanning…" : ""}`;
    row.append(path, detail);
    return row;
  }));
  element("scan-found-count").textContent = `${plural(progress.found.length, "item")} found so far`;
};

const waitForScan = async () => {
  element("scan-progress").hidden = false;
  element("report-summary").replaceChildren();
  element("report").replaceChildren();
  element("candidates").replaceChildren();
  try {
    for (;;) {
      const progress = await api("/api/progress");
      renderProgress(progress);
      if (!progress.running) {
        if (progress.error) throw new Error(`Scan did not complete: ${progress.error}`);
        return;
      }
      await new Promise((resolve) => { setTimeout(resolve, 500); });
    }
  } finally {
    element("scan-progress").hidden = true;
  }
};

const scanAndRender = async () => {
  await waitForScan();
  renderState(await api("/api/state"));
  element("status").textContent = state.scan_status === "complete"
    ? "Scan saved. The inventory and progress comparison are updated."
    : "Scan saved with incomplete coverage. Review scan errors; cleanup is disabled for this scan.";
};

const renderOutcomes = (outcomes) => {
  element("outcomes").replaceChildren();
  element("outcome-panel").hidden = outcomes.length === 0;
  for (const outcome of outcomes) {
    const item = document.createElement("li");
    item.textContent = `${pathLabel(outcome.path)}: ${outcome.message}`;
    item.className = outcome.status === "succeeded" ? "gain" : "caution";
    element("outcomes").append(item);
  }
};

element("candidates").addEventListener("click", (event) => {
  const button = event.target.closest("button.suggest-root");
  if (!button) return;
  element("action-root").value = button.dataset.root;
  element("allow-confirmation").value = "";
  element("allow-root-details").open = true;
  element("allow-root-details").scrollIntoView({ block: "center" });
  element("allow-confirmation").focus();
  element("status").textContent = "Folder filled in. Check it, type ALLOW and approve to unlock it (and folders inside it).";
});

element("candidates").addEventListener("change", (event) => {
  const input = event.target;
  if (input.checked) chosen.add(Number(input.value));
  else chosen.delete(Number(input.value));
  const previousBatch = batch;
  clearPreview();
  updateSelection();
  if (previousBatch) {
    command("Selection changed; cancelling the previous preview...", async () => {
      await api("/api/cancel", { batch_id: previousBatch.batch_id, confirmation: "" });
      element("status").textContent = "Selection changed. Create a fresh preview before approving cleanup.";
    });
  }
});

const selectionChanged = () => {
  const previousBatch = batch;
  clearPreview();
  renderCandidates();
  if (previousBatch) {
    command("Selection changed; cancelling the previous preview...", async () => {
      await api("/api/cancel", { batch_id: previousBatch.batch_id, confirmation: "" });
      element("status").textContent = "Selection changed. Create a fresh preview before approving cleanup.";
    });
  }
};

element("candidate-sort").addEventListener("change", renderCandidates);
element("candidate-kind").addEventListener("change", renderCandidates);

element("select-shown").addEventListener("click", () => {
  for (const candidate of shownCandidates()) {
    if (chosen.size >= MAX_SELECTION) break;
    if (!candidate.disabled_reason) chosen.add(candidate.id);
  }
  selectionChanged();
});

element("clear-selection").addEventListener("click", () => {
  chosen.clear();
  selectionChanged();
});

element("rescan").addEventListener("click", () => command("Scanning and saving a new report. Large folders may take several minutes...", async () => {
  clearPreview();
  chosen.clear();
  await api("/api/scan", {});
  await scanAndRender();
}));

element("allow-root-form").addEventListener("submit", (event) => {
  event.preventDefault();
  command("Checking and approving this exact root...", async () => {
    renderState(await api("/api/allow-root", {
      path: element("action-root").value,
      confirmation: element("allow-confirmation").value,
    }));
    element("allow-confirmation").value = "";
    element("status").textContent = "Cleanup root approved. Select exact folders, then preview.";
  });
});

element("preview").addEventListener("click", () => command("Checking every selected folder and creating immutable plans...", async () => {
  clearPreview();
  batch = await api("/api/plan", { scan_id: state.scan_id, candidate_ids: selection() });
  element("preview-items").replaceChildren();
  for (const plan of batch.items) {
    const item = document.createElement("li");
    const path = document.createElement("code");
    path.textContent = pathLabel(plan.path);
    const details = document.createElement("p");
    details.textContent = `${plan.file_count} files; ${plan.allocated_size} on disk; ${plan.logical_size} logical. Expires ${plan.expires_at}. Destination: operating-system Trash.`;
    item.append(path, details);
    element("preview-items").append(item);
  }
  element("preview-skipped").replaceChildren(...batch.skipped.map((skip) => {
    const item = document.createElement("li");
    item.className = "caution";
    item.textContent = `${pathLabel(skip.path)}: ${skip.message}`;
    return item;
  }));
  element("preview-skipped-panel").hidden = batch.skipped.length === 0;
  element("expected-confirmation").textContent = batch.confirmation;
  element("preview-panel").hidden = false;
  element("preview-title").focus();
  element("status").textContent = "Preview ready. Nothing has moved. Review every path before confirming.";
}));

element("cancel-preview").addEventListener("click", () => command("Cancelling this preview...", async () => {
  await api("/api/cancel", { batch_id: batch.batch_id, confirmation: "" });
  clearPreview();
  element("status").textContent = "Preview cancelled. Nothing was moved.";
}));

element("apply-form").addEventListener("submit", (event) => {
  event.preventDefault();
  if (!batch) return;
  command("Rechecking approved plans and moving only previewed folders to Trash...", async () => {
    const result = await api("/api/apply", {
      batch_id: batch.batch_id,
      confirmation: element("trash-confirmation").value,
    });
    clearPreview();
    chosen.clear();
    renderOutcomes(result.outcomes);
    const failed = result.outcomes.some((outcome) => outcome.status !== "succeeded");
    element("outcome-panel").hidden = false;
    element("outcome-title").focus();
    element("candidates").replaceChildren();
    element("status").textContent = failed
      ? "Some folders could not be moved. Review each outcome, then re-scan."
      : "Approved folders moved to Trash. Re-scan to update the report.";
  });
});

command("Connecting to the local CLI session...", async () => {
  if (!token) throw new Error("Open the full dashboard URL printed by the running CLI.");
  renderState(await api("/api/state"));
  if (state.scanning) {
    element("status").textContent = "A scan is already running. Showing its progress...";
    await scanAndRender();
    return;
  }
  element("status").textContent = state.cleanup_enabled
    ? "Ready. Re-scan to populate the inventory, then select and preview exact folders."
    : "Ready for read-only re-scans. Restart with --enable-cleanup to permit approved Trash plans.";
});

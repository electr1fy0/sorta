package tui

import (
	"errors"
	"strings"
	"testing"

	tea "github.com/charmbracelet/bubbletea"
	"github.com/electr1fy0/sorta/internal/core"
)

func makeTestOps() []core.FileOperation {
	return []core.FileOperation{
		{
			OpType:   core.OpMove,
			File:     core.FileEntry{RootDir: "/root", SourcePath: "/root/doc.pdf"},
			DestPath: "/root/PDFs/doc.pdf",
		},
		{
			OpType:   core.OpDedupe,
			File:     core.FileEntry{RootDir: "/root", SourcePath: "/root/pic.png"},
			DestPath: "/root/duplicates/pic_123.png",
		},
		{
			OpType: core.OpDelete,
			File:   core.FileEntry{RootDir: "/root", SourcePath: "/root/temp.tmp"},
		},
		{
			OpType:   core.OpRename,
			File:     core.FileEntry{RootDir: "/root", SourcePath: "/root/notes.txt"},
			DestPath: "/root/notes_clean.txt",
		},
		{
			OpType: core.OpSkip,
			File:   core.FileEntry{RootDir: "/root", SourcePath: "/root/ignore.me"},
		},
	}
}

func TestTUI_Model_Init_AndUpdate(t *testing.T) {
	ops := makeTestOps()
	m := initialModel("/root", ops)

	if m.Init() != nil {
		t.Error("expected Init() to return nil")
	}

	// 1. WindowSizeMsg
	newModel, _ := m.Update(tea.WindowSizeMsg{Width: 80, Height: 24})
	m = newModel.(model)
	if m.viewport.Width != 80 {
		t.Errorf("expected viewport width 80, got %d", m.viewport.Width)
	}

	// 2. Cursor navigation: down, j, up, k
	newModel, _ = m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune("j")})
	m = newModel.(model)
	if m.cursor != 1 {
		t.Errorf("cursor after 'j' = %d, want 1", m.cursor)
	}

	newModel, _ = m.Update(tea.KeyMsg{Type: tea.KeyDown})
	m = newModel.(model)
	if m.cursor != 2 {
		t.Errorf("cursor after KeyDown = %d, want 2", m.cursor)
	}

	newModel, _ = m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune("k")})
	m = newModel.(model)
	if m.cursor != 1 {
		t.Errorf("cursor after 'k' = %d, want 1", m.cursor)
	}

	newModel, _ = m.Update(tea.KeyMsg{Type: tea.KeyUp})
	m = newModel.(model)
	if m.cursor != 0 {
		t.Errorf("cursor after KeyUp = %d, want 0", m.cursor)
	}

	// Boundary up
	newModel, _ = m.Update(tea.KeyMsg{Type: tea.KeyUp})
	m = newModel.(model)
	if m.cursor != 0 {
		t.Errorf("cursor at top boundary = %d, want 0", m.cursor)
	}

	// 3. Space toggle
	if !m.selected[0] {
		t.Error("expected index 0 to be initially selected")
	}
	newModel, _ = m.Update(tea.KeyMsg{Type: tea.KeySpace})
	m = newModel.(model)
	if m.selected[0] {
		t.Error("expected index 0 to be unselected after Space")
	}
	newModel, _ = m.Update(tea.KeyMsg{Type: tea.KeySpace})
	m = newModel.(model)
	if !m.selected[0] {
		t.Error("expected index 0 to be selected again after Space")
	}

	// 4. 'a' toggle all
	newModel, _ = m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune("a")})
	m = newModel.(model)
	if len(m.selected) != 0 {
		t.Errorf("expected 0 selected after 'a' on all-selected, got %d", len(m.selected))
	}
	newModel, _ = m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune("a")})
	m = newModel.(model)
	if len(m.selected) != len(ops) {
		t.Errorf("expected all %d selected after 'a' on none-selected, got %d", len(ops), len(m.selected))
	}

	// 5. Scrolling viewport offsets
	m.viewport.Height = 2
	m.cursor = 4
	m.updateViewport()
	if m.viewport.YOffset < 2 {
		t.Errorf("expected YOffset adjusted, got %d", m.viewport.YOffset)
	}
	m.cursor = 0
	m.updateViewport()
	if m.viewport.YOffset != 0 {
		t.Errorf("expected YOffset 0, got %d", m.viewport.YOffset)
	}

	// 6. Abort keys
	for _, key := range []string{"q", "ctrl+c", "esc"} {
		testM := initialModel("/root", ops)
		updated, cmd := testM.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune(key)})
		if cmd == nil {
			t.Errorf("key %q: expected quit cmd", key)
		}
		tm := updated.(model)
		if !tm.aborted || !tm.quitting {
			t.Errorf("key %q: expected aborted and quitting true", key)
		}
	}

	// 7. Enter key
	testM := initialModel("/root", ops)
	updated, cmd := testM.Update(tea.KeyMsg{Type: tea.KeyEnter})
	if cmd == nil {
		t.Error("expected quit cmd on Enter")
	}
	tm := updated.(model)
	if !tm.quitting || tm.aborted {
		t.Error("expected quitting=true, aborted=false on Enter")
	}

	// 8. Other key
	ignored, cmd := m.Update(tea.KeyMsg{Type: tea.KeyRunes, Runes: []rune("z")})
	if cmd != nil || ignored == nil {
		t.Error("expected no-op on 'z'")
	}
}

func TestTUI_View(t *testing.T) {
	ops := makeTestOps()
	m := initialModel("/root", ops)

	// 1. Initializing (Width == 0)
	if view := m.View(); view != "Initializing..." {
		t.Errorf("expected 'Initializing...', got %q", view)
	}

	// 2. Normal view
	m.viewport.Width = 80
	m.viewport.Height = 10
	m.updateViewport()
	view := m.View()
	if !strings.Contains(view, "Review Operations") {
		t.Errorf("expected view to contain header, got %q", view)
	}

	// 3. Quitting view
	m.quitting = true
	if view := m.View(); view != "" {
		t.Errorf("expected empty string when quitting, got %q", view)
	}
}

func TestSelectOperations_Confirm(t *testing.T) {
	orig := runProgram
	defer func() { runProgram = orig }()

	ops := makeTestOps()
	runProgram = func(m tea.Model, opts ...tea.ProgramOption) (tea.Model, error) {
		mod := m.(model)
		// Simulates user confirming with indices 0 and 1 selected
		mod.selected = map[int]bool{0: true, 1: true}
		mod.quitting = true
		return mod, nil
	}

	selected, err := SelectOperations("/root", ops)
	if err != nil {
		t.Fatalf("SelectOperations failed: %v", err)
	}
	if len(selected) != 2 {
		t.Errorf("expected 2 selected ops, got %d", len(selected))
	}
}

func TestSelectOperations_Abort(t *testing.T) {
	orig := runProgram
	defer func() { runProgram = orig }()

	ops := makeTestOps()
	runProgram = func(m tea.Model, opts ...tea.ProgramOption) (tea.Model, error) {
		mod := m.(model)
		mod.aborted = true
		return mod, nil
	}

	_, err := SelectOperations("/root", ops)
	if err == nil {
		t.Fatal("expected cancellation error, got nil")
	}
	if !strings.Contains(err.Error(), "operation cancelled by user") {
		t.Errorf("unexpected error message: %v", err)
	}
}

func TestSelectOperations_Error(t *testing.T) {
	orig := runProgram
	defer func() { runProgram = orig }()

	ops := makeTestOps()
	runProgram = func(m tea.Model, opts ...tea.ProgramOption) (tea.Model, error) {
		return nil, errors.New("tea program error")
	}

	_, err := SelectOperations("/root", ops)
	if err == nil {
		t.Fatal("expected error, got nil")
	}
}

package secretstore

import (
	"os"
	"path/filepath"
	"testing"
)

func TestLoadOrCreatePersists(t *testing.T) {
	dir := filepath.Join(t.TempDir(), "secrets")
	v1, created, err := LoadOrCreate(dir, "jwt.secret")
	if err != nil || !created || len(v1) < 40 {
		t.Fatalf("first call: v=%q created=%v err=%v", v1, created, err)
	}
	v2, created, err := LoadOrCreate(dir, "jwt.secret")
	if err != nil || created || v2 != v1 {
		t.Fatalf("second call: v=%q created=%v err=%v, want %q", v2, created, err, v1)
	}
	st, err := os.Stat(filepath.Join(dir, "jwt.secret"))
	if err != nil {
		t.Fatal(err)
	}
	if st.Mode().Perm() != 0o600 {
		t.Errorf("file mode = %v, want 0600", st.Mode().Perm())
	}
	dst, _ := os.Stat(dir)
	if dst.Mode().Perm() != 0o700 {
		t.Errorf("dir mode = %v, want 0700", dst.Mode().Perm())
	}
	left, _ := filepath.Glob(filepath.Join(dir, ".*tmp*"))
	if len(left) != 0 {
		t.Errorf("temp files left behind: %v", left)
	}
}

func TestLoadOrCreateDistinctNames(t *testing.T) {
	dir := t.TempDir()
	a, _, _ := LoadOrCreate(dir, "a")
	b, _, _ := LoadOrCreate(dir, "b")
	if a == b {
		t.Fatal("two secrets came out identical")
	}
}

func TestLoadOrCreateRejectsEmptyFileAndBadNames(t *testing.T) {
	dir := t.TempDir()
	if err := os.WriteFile(filepath.Join(dir, "k"), []byte("  \n"), 0o600); err != nil {
		t.Fatal(err)
	}
	if _, _, err := LoadOrCreate(dir, "k"); err == nil {
		t.Error("empty file accepted")
	}
	for _, n := range []string{"", ".", "..", "../x", `a\b`} {
		if _, _, err := LoadOrCreate(dir, n); err == nil {
			t.Errorf("name %q accepted", n)
		}
	}
}

func TestResolveEnvWins(t *testing.T) {
	dir := t.TempDir()
	t.Setenv("SENTINEL_TEST_SECRET", "from-env")
	v, src, created, err := Resolve("SENTINEL_TEST_SECRET", dir, "x")
	if err != nil || v != "from-env" || created || src == "" {
		t.Fatalf("got %q %q %v %v", v, src, created, err)
	}
	if _, err := os.Stat(filepath.Join(dir, "x")); !os.IsNotExist(err) {
		t.Error("file written although env var was set")
	}
	t.Setenv("SENTINEL_TEST_SECRET", "")
	v, _, created, err = Resolve("SENTINEL_TEST_SECRET", dir, "x")
	if err != nil || v == "" || !created {
		t.Fatalf("file fallback: %q %v %v", v, created, err)
	}
}

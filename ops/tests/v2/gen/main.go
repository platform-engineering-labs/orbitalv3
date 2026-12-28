// gen writes the state files the tests of `ops` read: a tree's state as the
// old orbital kept it, with storm, in a bbolt file. The records have the
// types and the fields the old orbital's had (opm/state/state.go at v0.2.8),
// since storm names a bucket for a record's type.
//
// Run it from this directory:
//
//	go run . ..
//
// It writes one file for each size of page, since bbolt takes the size from
// the machine it runs on and a file is read on any.
package main

import (
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"time"

	"github.com/asdine/storm"
	bolt "go.etcd.io/bbolt"
)

type PkgEntry struct {
	Name     string `storm:"id"`
	Manifest []byte
}

type FrozenEntry struct {
	PkgId string `storm:"id"`
}

type FsEntry struct {
	Key  string `storm:"id"`
	Path string `storm:"index"`
	Pkg  string `storm:"index"`
	Type string `storm:"index"`
}

type TransactionEntry struct {
	Key       string `storm:"id"`
	Id        string `storm:"index"`
	PkgId     string
	Operation string
	Date      *time.Time `storm:"index"`
}

type action map[string]any

// manifest is a manifest as the old orbital wrote one: the header's fields,
// two it kept for itself, and the actions, the signature first.
func manifest(name, version string, files int, requirements any, metadata any) []byte {
	actions := []action{
		{"type": "Signature", "fingerprint": "80:48:51:67", "ski": "cfc2229cfddaf405", "algo": "sha256", "value": strings.Repeat("ab", 256)},
		{"type": "Dir", "path": "bin", "owner": "root", "group": "admin", "mode": "0755"},
		{"type": "File", "path": "bin/" + name, "owner": "root", "group": "admin", "mode": "0755",
			"digest": strings.Repeat("0f", 32), "offset": 0, "csize": 12, "size": 34},
		{"type": "SymLink", "path": "bin/" + name + "-link", "owner": "root", "group": "admin", "target": name},
	}
	if files > 0 {
		actions = append(actions, action{"type": "Dir", "path": "share", "owner": "root", "group": "admin", "mode": "0755"},
			action{"type": "Dir", "path": "share/" + name, "owner": "root", "group": "admin", "mode": "0755"})
	}
	for i := 0; i < files; i++ {
		actions = append(actions, action{"type": "File", "path": fmt.Sprintf("share/%s/file-%04d", name, i),
			"owner": "root", "group": "admin", "mode": "0644",
			"digest": fmt.Sprintf("%064x", i), "offset": 12 + i*10, "csize": 10, "size": 20})
	}
	// in the order the old orbital's struct has its fields
	type header struct {
		Name         string   `json:"name"`
		Version      string   `json:"version"`
		Publisher    string   `json:"publisher"`
		Originator   string   `json:"originator,omitempty"`
		License      string   `json:"license,omitempty"`
		Arch         string   `json:"arch"`
		OS           string   `json:"os"`
		Summary      string   `json:"summary"`
		Description  string   `json:"description"`
		Requirements any      `json:"requirements"`
		Metadata     any      `json:"metadata"`
		Priority     int      `json:"Priority"`
		Location     int      `json:"Location"`
		Actions      []action `json:"actions"`
	}
	written, err := json.Marshal(header{
		Name: name, Version: version, Publisher: "a.example", License: "Apache 2.0",
		Arch: "arm64", OS: "linux", Summary: name + " - a package", Description: "What " + name + " is.",
		Requirements: requirements, Metadata: metadata, Actions: actions,
	})
	if err != nil {
		panic(err)
	}
	return written
}

func write(path string, pageSize int) {
	_ = os.Remove(path)
	db, err := storm.Open(path, storm.BoltOptions(0644, &bolt.Options{PageSize: pageSize, NoFreelistSync: false}))
	if err != nil {
		panic(err)
	}
	defer db.Close()
	save := func(record any) {
		if err := db.Save(record); err != nil {
			panic(err)
		}
	}
	type pkg struct {
		name, version string
		files         int
		requirements  any
		metadata      any
	}
	packages := []pkg{
		{"app", "1.2.3_20260716T225337Z", 0,
			[]action{{"name": "lib", "method": "depends", "operator": "GTE", "version": "1.0.0"}, {"name": "tool", "method": "depends", "operator": "ANY"}},
			map[string]map[string]string{"display": {"kind": "plugin"}}},
		// one whose manifest is longer than a page of either size
		{"big", "0.9.0_20260801T000000Z", 400, nil, nil},
		{"lib", "1.0.0_20260101T000000Z", 3, nil, nil},
		{"tool", "2.0.0-rc.1_20260301T120000Z", 0, nil, nil},
	}
	// and enough of them that the bucket is more than one page
	for i := 0; i < 24; i++ {
		packages = append(packages, pkg{fmt.Sprintf("extra-%02d", i), "0.1.0_20260101T000000Z", 4, nil, nil})
	}
	when := time.Date(2026, 7, 20, 9, 37, 26, 0, time.UTC)
	for _, p := range packages {
		save(&PkgEntry{Name: p.name, Manifest: manifest(p.name, p.version, p.files, p.requirements, p.metadata)})
		id := p.name + "@" + p.version
		save(&TransactionEntry{Key: "3GlmhB9z3vj0KoNHX1nI2UsiaOK\x00" + id, Id: "3GlmhB9z3vj0KoNHX1nI2UsiaOK", PkgId: id, Operation: "install", Date: &when})
		for _, path := range []string{"bin", "bin/" + p.name} {
			kind := "File"
			if path == "bin" {
				kind = "Dir"
			}
			save(&FsEntry{Key: path + "\x00" + p.name, Path: path, Pkg: p.name, Type: kind})
		}
	}
	save(&FrozenEntry{PkgId: "tool@2.0.0-rc.1_20260301T120000Z"})
	save(&FrozenEntry{PkgId: "lib@1.0.0_20260101T000000Z"})
}

func main() {
	dir := os.Args[1]
	write(filepath.Join(dir, "state-4096.db"), 4096)
	write(filepath.Join(dir, "state-16384.db"), 16384)
	// one with nothing in it, as a tree that was made and never used has
	empty := filepath.Join(dir, "state-empty.db")
	_ = os.Remove(empty)
	db, err := storm.Open(empty, storm.BoltOptions(0644, &bolt.Options{PageSize: 4096}))
	if err != nil {
		panic(err)
	}
	db.Close()
}

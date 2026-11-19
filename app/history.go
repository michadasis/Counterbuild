package app

import (
	"encoding/json"
	"os"
	"path/filepath"
	"sync"
	"time"
)

// History remembers which completed items you build on each champion, so the
// overlay can lean toward your usual build over time.
type History struct {
	mu       sync.Mutex
	path     string
	Champs   map[string]map[int]int `json:"champs"`
	LastGame struct {
		Champ string `json:"champ"`
		Start int64  `json:"start"` // unix seconds
		Seen  []int  `json:"seen"`
	} `json:"lastGame"`
	dirty bool
}

func LoadHistory(path string) *History {
	h := &History{path: path, Champs: map[string]map[int]int{}}
	if b, err := os.ReadFile(path); err == nil {
		_ = json.Unmarshal(b, h)
	}
	if h.Champs == nil {
		h.Champs = map[string]map[int]int{}
	}
	return h
}

// sameGameSlack is how far the computed start of one game may move between
// polls. The start is the wall clock minus the game clock, so it shifts a
// little with request latency and lag; two games on the same champion can't
// start this close together.
const sameGameSlack = 2 * time.Minute

// Observe records newly completed items for a game on champ that started at
// start. Items already seen in that game are not counted again, also after a
// restart of the app mid-game.
func (h *History) Observe(champ string, start time.Time, completed []int) {
	h.mu.Lock()
	defer h.mu.Unlock()
	d := start.Unix() - h.LastGame.Start
	if d < 0 {
		d = -d
	}
	if h.LastGame.Champ != champ || time.Duration(d)*time.Second > sameGameSlack {
		h.LastGame.Champ = champ
		h.LastGame.Seen = nil
		h.dirty = true
	}
	// Follow small drift so a long game doesn't slowly slide out of the slack.
	if h.LastGame.Start != start.Unix() {
		h.LastGame.Start = start.Unix()
		h.dirty = true
	}
	seen := map[int]bool{}
	for _, id := range h.LastGame.Seen {
		seen[id] = true
	}
	for _, id := range completed {
		if seen[id] {
			continue
		}
		seen[id] = true
		h.LastGame.Seen = append(h.LastGame.Seen, id)
		m := h.Champs[champ]
		if m == nil {
			m = map[int]int{}
			h.Champs[champ] = m
		}
		m[id]++
		h.dirty = true
	}
}

// Affinity returns 0..0.8 per item: higher for items you build often on champ.
func (h *History) Affinity(champ string) map[int]float64 {
	h.mu.Lock()
	defer h.mu.Unlock()
	out := map[int]float64{}
	for id, n := range h.Champs[champ] {
		a := float64(n) / float64(n+3)
		if a > 0.8 {
			a = 0.8
		}
		out[id] = a
	}
	return out
}

// Save writes the file if anything changed.
func (h *History) Save() {
	h.mu.Lock()
	defer h.mu.Unlock()
	if !h.dirty || h.path == "" {
		return
	}
	b, err := json.Marshal(h)
	if err != nil {
		return
	}
	_ = os.MkdirAll(filepath.Dir(h.path), 0o755)
	if os.WriteFile(h.path+".tmp", b, 0o644) == nil && os.Rename(h.path+".tmp", h.path) == nil {
		h.dirty = false
	}
}

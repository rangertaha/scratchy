package service

import (
	"container/heap"
	"fmt"
	"maps"
	"slices"
	"strings"
)

// Waiting is what a queue may order pages by.
type Waiting struct {
	URL      string
	Depth    int
	Priority int
	// Promise is how likely the page is to hold an item, by its address: from 0 to 2,
	// and 3 for start URLs and what they redirect to.
	Promise int
	// Seq grows with each page that joins the job's queue.
	Seq int
}

// Before says whether a goes before b.
type Before func(a, b Waiting) bool

// ByPriority is the default: the highest priority first, then the pages that promise
// the most, those nearest to a start URL, then the oldest.
const ByPriority = "priority"

var queues = map[string]Before{
	ByPriority: func(a, b Waiting) bool {
		if a.Priority != b.Priority {
			return a.Priority > b.Priority
		}
		if a.Promise != b.Promise {
			return a.Promise > b.Promise
		}
		if a.Depth != b.Depth {
			return a.Depth < b.Depth
		}
		return a.Seq < b.Seq
	},
	"fifo": func(a, b Waiting) bool { return a.Seq < b.Seq },
	"lifo": func(a, b Waiting) bool { return a.Seq > b.Seq },
}

// RegisterQueue adds an order under the name that queue in the scheduler block
// gives. Call it before the services run, as from an init function.
func RegisterQueue(name string, b Before) { queues[name] = b }

func queueNamed(name string) (Before, error) {
	if b := queues[name]; b != nil {
		return b, nil
	}
	return nil, fmt.Errorf("there is no queue %q; there are: %s", name, strings.Join(slices.Sorted(maps.Keys(queues)), ", "))
}

// pageQueue holds a host's waiting pages. Pages held back come after those
// that may go at once.
type pageQueue struct {
	before Before
	pages  []*entry
}

func (q *pageQueue) Len() int { return len(q.pages) }
func (q *pageQueue) Less(i, j int) bool {
	a, b := q.pages[i], q.pages[j]
	if !a.NotBefore.Equal(b.NotBefore) {
		return a.NotBefore.Before(b.NotBefore)
	}
	return q.before(a.waiting(), b.waiting())
}
func (q *pageQueue) Swap(i, j int) { q.pages[i], q.pages[j] = q.pages[j], q.pages[i] }
func (q *pageQueue) Push(x any)    { q.pages = append(q.pages, x.(*entry)) }
func (q *pageQueue) Pop() any {
	n := len(q.pages) - 1
	e := q.pages[n]
	q.pages[n] = nil
	q.pages = q.pages[:n]
	return e
}

func (q *pageQueue) remove(e *entry) bool {
	i := slices.Index(q.pages, e)
	if i >= 0 {
		heap.Remove(q, i)
	}
	return i >= 0
}

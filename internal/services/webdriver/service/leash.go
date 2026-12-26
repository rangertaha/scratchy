package service

import (
	"io"
	"os/exec"
	"syscall"
)

// leash leads the process group of a browser. Its input is a pipe that this process holds,
// which closes however this process ends, even when it is killed. Its shell then ends the
// group and deletes the browser's folder.
type leash struct {
	cmd  *exec.Cmd
	pipe io.Closer
}

const watch = `trap '' TERM
read -r _
kill -TERM 0
sleep 1
rm -rf -- "$1"
rmdir -- "${1%/*}" 2>/dev/null
kill -KILL 0`

func newLeash(dir string, env []string) (*leash, error) {
	cmd := exec.Command("sh", "-c", watch, "leash", dir)
	cmd.Env, cmd.Dir = env, "/"
	cmd.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	pipe, err := cmd.StdinPipe()
	if err != nil {
		return nil, err
	}
	if err := cmd.Start(); err != nil {
		return nil, err
	}
	return &leash{cmd: cmd, pipe: pipe}, nil
}

// kill ends the group at once, the shell too.
func (l *leash) kill() {
	_ = syscall.Kill(-l.cmd.Process.Pid, syscall.SIGKILL)
	_ = l.cmd.Wait()
	_ = l.pipe.Close()
}

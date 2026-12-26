# Settings of the container image. It needs SCRATCHY_TOKEN. Mount a file of your own
# over /etc/scratchy/scratchy.hcl to change them; scratchy.hcl shows them all.

api {
  listen = "0.0.0.0:7410"
}

nats {
  listen = "127.0.0.1:7411" # for the commands run inside the container
}

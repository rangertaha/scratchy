# Topics besides those of IPTC. Scratchy reads this folder once, when it starts;
# a new or changed file needs a restart.

topic "local-news" {
  name       = "local news"
  parent     = "society" # a name or a code; without it the topic is at the top
  definition = "What happens in one town or county"

  # Names that sites use for it, by language.
  labels = {
    de = "Lokalnachrichten"
    fr = "actualités locales"
  }
}

topic "town-council" {
  name   = "town council"
  parent = "local-news" # the label of another topic
}

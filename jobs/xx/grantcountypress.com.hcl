job "grantcountypress.com" {
  title      = "Grant County Press"
  domains    = ["grantcountypress.com"]
  start_urls = [
    "https://grantcountypress.com/",
    "https://grantcountypress.com/index.php?option=com_content&view=featured&Itemid=101&format=feed&type=rss",
    "https://grantcountypress.com/index.php?option=com_content&view=featured&Itemid=101&format=feed&type=atom",
  ]

  rule {
    id = "articles"
    deny = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id = "profile"
    allow = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
    content_types = ["html"]
    follow        = false
    extractor     = "person"
  }

  rule {
    id            = "feeds"
    allow         = ["^/index\\.php\\?option=com_content&view=featured&Itemid=101&format=feed&type=rss$", "^/index\\.php\\?option=com_content&view=featured&Itemid=101&format=feed&type=atom$"]
    content_types = ["xml"]
  }

  # Any page is read, so only what states that it is an article is kept.
  extractor "article" {
    extends = "article"

    prop "type" {
      required = true
    }
  }

  settings {
    page_limit  = 40
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }
}

job "kaukasische-post.com" {
  enabled  = false
  schedule = "53 2 * * *"
  domains  = ["www.kaukasische-post.com"]
  start_urls = [
    "http://www.kaukasische-post.com/",
    "http://www.kaukasische-post.com/",
    "http://www.kaukasische-post.com/?feed=comments-rss2",
  ]

  rule {
    id            = "feeds"
    hosts         = ["www.kaukasische-post.com"]
    allow         = ["^/$", "^/\\?feed=comments\\-rss2$"]
    content_types = ["xml"]
  }

  rule {
    id    = "articles"
    allow = ["^/"]
    deny = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
    content_types = ["html"]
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

  settings {
    page_limit  = 40
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }

  place {
    country  = "GE"
    city     = "Tbilisi"
    wikidata = "Q994"
  }
}

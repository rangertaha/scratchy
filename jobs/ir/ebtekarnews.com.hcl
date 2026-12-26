job "ebtekarnews.com" {
  schedule = "46 9 * * *"
  domains  = ["ebtekarnews.com"]
  start_urls = [
    "http://ebtekarnews.com/Ebtekar/Home.aspx",
    "https://ebtekarnews.com/index.php?mod=rss",
    "https://ebtekarnews.com/index.php?mod=rss&rssmode=dzen",
    "https://ebtekarnews.com/index.php?mod=rss&do=cat&category=online",
    "https://ebtekarnews.com/index.php?mod=rss&do=cat&rssmode=dzen&category=online",
    "https://ebtekarnews.com/index.php?mod=rss&do=cat&category=news",
    "https://ebtekarnews.com/index.php?mod=rss&do=cat&rssmode=dzen&category=news",
  ]

  rule {
    id    = "feeds"
    hosts = ["ebtekarnews.com"]
    allow = [
      "^/index\\.php\\?mod=rss$",
      "^/index\\.php\\?mod=rss\\&rssmode=dzen$",
      "^/index\\.php\\?mod=rss\\&do=cat\\&category=online$",
      "^/index\\.php\\?mod=rss\\&do=cat\\&rssmode=dzen\\&category=online$",
      "^/index\\.php\\?mod=rss\\&do=cat\\&category=news$",
      "^/index\\.php\\?mod=rss\\&do=cat\\&rssmode=dzen\\&category=news$",
    ]
    content_types = ["xml"]
  }

  rule {
    id    = "articles"
    allow = ["^/"]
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

  settings {
    page_limit  = 40
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }

  place {
    country = "IR"
  }
}

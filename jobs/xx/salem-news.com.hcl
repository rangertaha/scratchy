job "salem-news.com" {
  title      = "Salem News"
  domains    = ["salem-news.com"]
  start_urls = ["http://salem-news.com/", "http://salem-news.com/rss/rss.xml"]

  rule {
    id            = "articles"
    allow         = ["^/articles/[a-z]+\\d+/[^/]+\\.php"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "links"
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

  rule {
    id            = "feeds"
    allow         = ["^/rss/rss\\.xml$"]
    content_types = ["xml"]
  }

  extractor "article" {
    extends = "article"

    prop "title" {
      required = true
      selector {
        kind  = "css"
        value = "h1.title"
      }
    }

    prop "body" {
      type     = "list(string)"
      required = true
      selector {
        kind  = "css"
        value = "p.story"
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind  = "css"
        value = "td.mt a"
        then {
          kind  = "regex"
          value = "Articles for (\\w+ \\d+, \\d{4})"
        }
        transform "date" {
          format = "%B %d, %Y"
        }
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind  = "css"
        value = "b.byline"
      }
    }
  }

  settings {
    page_limit  = 40
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }
}

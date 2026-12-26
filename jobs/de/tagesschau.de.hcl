job "tagesschau.de" {
  title    = "tagesschau.de"
  lang     = "de"
  enabled  = false
  schedule = "27 3 * * *"
  domains  = ["www.tagesschau.de"]
  start_urls = [
    "https://www.tagesschau.de/index~rss2.xml",
    "https://www.tagesschau.de/inland/index~rss2.xml",
    "https://www.tagesschau.de/ausland/index~rss2.xml",
    "https://www.tagesschau.de/inland",
    "https://www.tagesschau.de/ausland",
  ]

  rule {
    id            = "feeds"
    allow         = ["^/([a-z0-9-]+/)*index~rss2\\.xml$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+(/[a-z0-9-]+)*/[a-z0-9-]+-\\d+\\.html$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "sections"
    allow         = ["^/(inland|ausland|wirtschaft|wissen|investigativ|faktenfinder)/?$"]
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

  extractor "article" {
    extends = "article"

    prop "title" {
      selector {
        kind     = "css"
        value    = "h1.article-head__headline .seitenkopf__headline--text"
        priority = 10
      }
      selector {
        kind     = "css"
        value    = "h1.article-head__headline"
        priority = 9
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:title']@content"
        priority = 1
      }
      selector {
        kind     = "jsonld"
        value    = "$..headline"
        priority = 1
      }
    }

    prop "description" {
      selector {
        kind     = "css"
        value    = ".article-head__shorttext"
        priority = 10
      }
      selector {
        kind     = "attr"
        value    = "meta[name='description']@content"
        priority = 1
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:description']@content"
        priority = 1
      }
    }

    prop "body" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = "p.textabsatz"
        priority = 10
      }
      selector {
        kind     = "css"
        value    = "article p"
        priority = 1
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = ".authorline__author"
        priority = 10
        transform "replace" {
          pattern = "^\\s*(Ein[a-z]* \\S+ )?[Vv]on\\s+"
          with    = ""
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[name='author']@content"
        priority = 9
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle')].author..name"
        priority = 8
      }
      selector {
        kind     = "jsonld"
        value    = "$..author..name"
        priority = 1
      }
      selector {
        kind     = "attr"
        value    = "meta[name='author']@content"
        priority = 1
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle')].datePublished"
        priority = 10
        transform "date" {
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:published_time']@content"
        priority = 1
        transform "date" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$..datePublished"
        priority = 1
        transform "date" {
        }
      }
    }

    prop "modified" {
      type = "date"
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle')].dateModified"
        priority = 10
        transform "date" {
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:modified_time']@content"
        priority = 1
        transform "date" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$..dateModified"
        priority = 1
        transform "date" {
        }
      }
    }
  }

  settings {
    page_limit  = 200
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }
}

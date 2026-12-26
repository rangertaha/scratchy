job "thehindu.com" {
  title    = "The Hindu"
  lang     = "en"
  enabled  = false
  schedule = "14 16 * * *"
  domains  = ["www.thehindu.com"]
  start_urls = [
    "https://www.thehindu.com/news/national/feeder/default.rss",
    "https://www.thehindu.com/news/international/feeder/default.rss",
    "https://www.thehindu.com/feeder/default.rss",
    "https://www.thehindu.com/news/national/",
    "https://www.thehindu.com/news/international/",
  ]

  rule {
    id            = "feeds"
    allow         = ["^/([a-z0-9-]+/)*feeder/default\\.rss$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[A-Za-z0-9-]+(/[A-Za-z0-9-]+)*/[^/]+/article\\d+\\.ece$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "sections"
    allow         = ["^/(news|news/national|news/international|business|sci-tech|sport|opinion)/$"]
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
        value    = "h1.title"
        priority = 10
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle')].headline"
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
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle')].description"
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
        value    = ".articlebodycontent > p"
        priority = 10
      }
      selector {
        kind     = "css"
        value    = ".articlebodycontent p"
        priority = 9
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
        value    = ".author-name .person-name"
        priority = 10
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle')].author..name"
        priority = 9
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
